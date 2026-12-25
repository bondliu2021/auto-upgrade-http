//! 纯 Direct3D 11 渲染后端（不依赖 OpenGL / wgpu / Vulkan）。
//!
//! 仅实现 egui 0.27 需要的功能：把 egui 细分后的三角形（顶点位置/UV/颜色）
//! 通过一个 HLSL 着色器绘制到 DXGI 交换链；字体与图标图集以 RGBA8 纹理上传。
//! 设备优先使用硬件 D3D11，失败时回退到系统自带的 WARP 软件光栅器（Win7+ 可用）。
#![cfg(windows)]

use std::collections::HashMap;

use egui::epaint::{ClippedPrimitive, Primitive};
use egui::{ColorImage, TextureId, TexturesDelta};
use windows::core::PCSTR;
use windows::Win32::Foundation::{HMODULE, BOOL, HWND, RECT};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_11_0, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

#[repr(C)]
#[derive(Clone, Copy)]
struct Vertex {
    pos: [f32; 2],
    uv: [f32; 2],
    color: [u8; 4],
}

struct TextureEntry {
    _tex: ID3D11Texture2D,
    srv: ID3D11ShaderResourceView,
    _size: [u32; 2],
}

struct DrawCmd {
    index_offset: u32,
    index_count: u32,
    vertex_offset: i32,
    clip: [i32; 4], // left, top, right, bottom (物理像素)
    texture: TextureId,
}

const SHADER_SRC: &str = r#"
cbuffer Locals : register(b0) {
    float2 screen_size;
    float2 _pad;
};
struct VSIn {
    float2 pos : POSITION;
    float2 uv : TEXCOORD0;
    float4 color : COLOR0;
};
struct PSIn {
    float4 pos : SV_POSITION;
    float2 uv : TEXCOORD0;
    float4 color : COLOR0;
};
PSIn vs_main(VSIn i) {
    PSIn o;
    o.pos = float4(2.0 * i.pos.x / screen_size.x - 1.0,
                   1.0 - 2.0 * i.pos.y / screen_size.y, 0.0, 1.0);
    o.uv = i.uv;
    o.color = i.color;
    return o;
}
Texture2D tex : register(t0);
SamplerState samp : register(s0);
float4 ps_main(PSIn i) : SV_Target {
    return i.color * tex.Sample(samp, i.uv);
}
"#;

pub struct D3d11Renderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    swap_chain: IDXGISwapChain,
    rtv: Option<ID3D11RenderTargetView>,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    input_layout: ID3D11InputLayout,
    cbuffer: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    rasterizer: ID3D11RasterizerState,
    blend: ID3D11BlendState,
    textures: HashMap<TextureId, TextureEntry>,
    vb: Option<ID3D11Buffer>,
    vb_cap: usize,
    ib: Option<ID3D11Buffer>,
    ib_cap: usize,
    width: u32,
    height: u32,
}

fn compile_shader(src: &str, entry: &str, target: &str) -> Result<Vec<u8>, String> {
    let entry_c = format!("{entry}\0");
    let target_c = format!("{target}\0");
    unsafe {
        let mut blob: Option<ID3DBlob> = None;
        let mut errs: Option<ID3DBlob> = None;
        let res = D3DCompile(
            src.as_ptr() as *const core::ffi::c_void,
            src.len(),
            PCSTR(b"egui.hlsl\0".as_ptr()),
            None,
            None,
            PCSTR(entry_c.as_ptr()),
            PCSTR(target_c.as_ptr()),
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut blob,
            Some(&mut errs),
        );
        if let Err(e) = res {
            let msg = errs
                .as_ref()
                .map(|b| {
                    let p = b.GetBufferPointer() as *const u8;
                    let n = b.GetBufferSize();
                    String::from_utf8_lossy(std::slice::from_raw_parts(p, n)).into_owned()
                })
                .unwrap_or_else(|| format!("{e}"));
            return Err(format!("HLSL 着色器编译失败（{entry}）：{msg}"));
        }
        let blob = blob.ok_or_else(|| "HLSL 着色器编译未返回字节码".to_string())?;
        let p = blob.GetBufferPointer() as *const u8;
        let n = blob.GetBufferSize();
        Ok(std::slice::from_raw_parts(p, n).to_vec())
    }
}

impl D3d11Renderer {
    pub fn new(hwnd: isize, width: u32, height: u32) -> Result<Self, String> {
        let width = width.max(1);
        let height = height.max(1);
        unsafe {
            let sd = DXGI_SWAP_CHAIN_DESC {
                BufferDesc: DXGI_MODE_DESC {
                    Width: width,
                    Height: height,
                    RefreshRate: DXGI_RATIONAL { Numerator: 60, Denominator: 1 },
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    ScanlineOrdering: DXGI_MODE_SCANLINE_ORDER_UNSPECIFIED,
                    Scaling: DXGI_MODE_SCALING_UNSPECIFIED,
                },
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                OutputWindow: HWND(hwnd),
                Windowed: BOOL::from(true),
                SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
                Flags: 0,
            };
            let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0];
            let mut last_err = String::new();
            let mut created: Option<(IDXGISwapChain, ID3D11Device, ID3D11DeviceContext)> = None;
            for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
                let mut swap_chain: Option<IDXGISwapChain> = None;
                let mut device: Option<ID3D11Device> = None;
                let mut context: Option<ID3D11DeviceContext> = None;
                let res = D3D11CreateDeviceAndSwapChain(
                    None,
                    driver,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_FLAG(0),
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&sd),
                    Some(&mut swap_chain),
                    Some(&mut device),
                    None,
                    Some(&mut context),
                );
                match res {
                    Ok(()) => match (swap_chain, device, context) {
                        (Some(sc), Some(d), Some(c)) => {
                            created = Some((sc, d, c));
                            break;
                        }
                        _ => last_err = "D3D11 设备创建返回空对象".into(),
                    },
                    Err(e) => last_err = format!("{e}"),
                }
            }
            let Some((swap_chain, device, context)) = created else {
                return Err(format!("Direct3D 11 设备/交换链创建失败：{last_err}"));
            };

            // 着色器
            let vs_code = compile_shader(SHADER_SRC, "vs_main", "vs_4_0")?;
            let ps_code = compile_shader(SHADER_SRC, "ps_main", "ps_4_0")?;
            let mut vs: Option<ID3D11VertexShader> = None;
            device
                .CreateVertexShader(&vs_code, None, Some(&mut vs))
                .map_err(|e| format!("创建顶点着色器失败：{e}"))?;
            let vs = vs.ok_or("顶点着色器为空")?;
            let mut ps: Option<ID3D11PixelShader> = None;
            device
                .CreatePixelShader(&ps_code, None, Some(&mut ps))
                .map_err(|e| format!("创建像素着色器失败：{e}"))?;
            let ps = ps.ok_or("像素着色器为空")?;

            let layout_desc = [
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: PCSTR(b"POSITION\0".as_ptr()),
                    SemanticIndex: 0,
                    Format: DXGI_FORMAT_R32G32_FLOAT,
                    InputSlot: 0,
                    AlignedByteOffset: 0,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    InstanceDataStepRate: 0,
                },
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: PCSTR(b"TEXCOORD\0".as_ptr()),
                    SemanticIndex: 0,
                    Format: DXGI_FORMAT_R32G32_FLOAT,
                    InputSlot: 0,
                    AlignedByteOffset: 8,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    InstanceDataStepRate: 0,
                },
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: PCSTR(b"COLOR\0".as_ptr()),
                    SemanticIndex: 0,
                    Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                    InputSlot: 0,
                    AlignedByteOffset: 16,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    InstanceDataStepRate: 0,
                },
            ];
            let mut input_layout: Option<ID3D11InputLayout> = None;
            device
                .CreateInputLayout(&layout_desc, &vs_code, Some(&mut input_layout))
                .map_err(|e| format!("创建输入布局失败：{e}"))?;
            let input_layout = input_layout.ok_or("输入布局为空")?;

            // 常量缓冲
            let cb_desc = D3D11_BUFFER_DESC {
                ByteWidth: 16,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                MiscFlags: 0,
                StructureByteStride: 0,
            };
            let mut cbuffer: Option<ID3D11Buffer> = None;
            device
                .CreateBuffer(&cb_desc, None, Some(&mut cbuffer))
                .map_err(|e| format!("创建常量缓冲失败：{e}"))?;
            let cbuffer = cbuffer.ok_or("常量缓冲为空")?;

            // 采样器：线性过滤 + Clamp（与 egui 其他后端一致）
            let samp_desc = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MipLODBias: 0.0,
                MaxAnisotropy: 1,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                BorderColor: [0.0; 4],
                MinLOD: 0.0,
                MaxLOD: f32::MAX,
            };
            let mut sampler: Option<ID3D11SamplerState> = None;
            device
                .CreateSamplerState(&samp_desc, Some(&mut sampler))
                .map_err(|e| format!("创建采样器失败：{e}"))?;
            let sampler = sampler.ok_or("采样器为空")?;

            // 光栅化：启用裁剪矩形（scissor），不剔除
            let rast_desc = D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                CullMode: D3D11_CULL_NONE,
                FrontCounterClockwise: BOOL::from(false),
                DepthBias: 0,
                DepthBiasClamp: 0.0,
                SlopeScaledDepthBias: 0.0,
                DepthClipEnable: BOOL::from(true),
                ScissorEnable: BOOL::from(true),
                MultisampleEnable: BOOL::from(false),
                AntialiasedLineEnable: BOOL::from(false),
            };
            let mut rasterizer: Option<ID3D11RasterizerState> = None;
            device
                .CreateRasterizerState(&rast_desc, Some(&mut rasterizer))
                .map_err(|e| format!("创建光栅化状态失败：{e}"))?;
            let rasterizer = rasterizer.ok_or("光栅化状态为空")?;

            // 混合：egui 输出预乘 alpha
            let mut blend_desc: D3D11_BLEND_DESC = std::mem::zeroed();
            blend_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: BOOL::from(true),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_INV_DEST_ALPHA,
                DestBlendAlpha: D3D11_BLEND_ONE,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let mut blend: Option<ID3D11BlendState> = None;
            device
                .CreateBlendState(&blend_desc, Some(&mut blend))
                .map_err(|e| format!("创建混合状态失败：{e}"))?;
            let blend = blend.ok_or("混合状态为空")?;

            let mut renderer = Self {
                device,
                context,
                swap_chain,
                rtv: None,
                vs,
                ps,
                input_layout,
                cbuffer,
                sampler,
                rasterizer,
                blend,
                textures: HashMap::new(),
                vb: None,
                vb_cap: 0,
                ib: None,
                ib_cap: 0,
                width,
                height,
            };
            renderer.recreate_rtv()?;
            Ok(renderer)
        }
    }

    fn recreate_rtv(&mut self) -> Result<(), String> {
        unsafe {
            let back: ID3D11Texture2D = self
                .swap_chain
                .GetBuffer(0)
                .map_err(|e| format!("获取交换链后台缓冲失败：{e}"))?;
            let mut rtv: Option<ID3D11RenderTargetView> = None;
            self.device
                .CreateRenderTargetView(&back, None, Some(&mut rtv))
                .map_err(|e| format!("创建渲染目标视图失败：{e}"))?;
            self.rtv = rtv;
            Ok(())
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        if width == self.width && height == self.height {
            return;
        }
        self.width = width;
        self.height = height;
        unsafe {
            self.rtv = None;
            let _ = self.context.Flush();
            if let Err(e) =
                self.swap_chain
                    .ResizeBuffers(0, width, height, DXGI_FORMAT_UNKNOWN, 0)
            {
                crate::platform::warn_log(&format!("交换链 ResizeBuffers 失败: {e}"));
                return;
            }
            if let Err(e) = self.recreate_rtv() {
                crate::platform::warn_log(&format!("重建渲染目标失败: {e}"));
            }
        }
    }

    fn ensure_buffers(&mut self, vb_bytes: usize, ib_bytes: usize) -> Result<(), String> {
        unsafe {
            if self.vb.is_none() || self.vb_cap < vb_bytes {
                let cap = vb_bytes.next_power_of_two().max(64 * 1024);
                let desc = D3D11_BUFFER_DESC {
                    ByteWidth: cap as u32,
                    Usage: D3D11_USAGE_DYNAMIC,
                    BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                    MiscFlags: 0,
                    StructureByteStride: 0,
                };
                let mut vb: Option<ID3D11Buffer> = None;
                self.device
                    .CreateBuffer(&desc, None, Some(&mut vb))
                    .map_err(|e| format!("创建顶点缓冲失败：{e}"))?;
                self.vb = vb;
                self.vb_cap = cap;
            }
            if self.ib.is_none() || self.ib_cap < ib_bytes {
                let cap = ib_bytes.next_power_of_two().max(64 * 1024);
                let desc = D3D11_BUFFER_DESC {
                    ByteWidth: cap as u32,
                    Usage: D3D11_USAGE_DYNAMIC,
                    BindFlags: D3D11_BIND_INDEX_BUFFER.0 as u32,
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                    MiscFlags: 0,
                    StructureByteStride: 0,
                };
                let mut ib: Option<ID3D11Buffer> = None;
                self.device
                    .CreateBuffer(&desc, None, Some(&mut ib))
                    .map_err(|e| format!("创建索引缓冲失败：{e}"))?;
                self.ib = ib;
                self.ib_cap = cap;
            }
        }
        Ok(())
    }

    fn apply_textures(&mut self, delta: &TexturesDelta) -> Result<(), String> {
        for (id, image_delta) in &delta.set {
            let size = image_delta.image.size();
            let (tw, th) = (size[0], size[1]);
            let mut rgba: Vec<u8> = Vec::with_capacity(tw * th * 4);
            match &image_delta.image {
                egui::ImageData::Color(img) => {
                    for p in &img.pixels {
                        rgba.extend_from_slice(&p.to_array());
                    }
                }
                egui::ImageData::Font(font) => {
                    for p in font.srgba_pixels(None) {
                        rgba.extend_from_slice(&p.to_array());
                    }
                }
            }
            unsafe {
                match image_delta.pos {
                    None => {
                        // 全量创建/替换
                        let desc = D3D11_TEXTURE2D_DESC {
                            Width: tw as u32,
                            Height: th as u32,
                            MipLevels: 1,
                            ArraySize: 1,
                            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                            Usage: D3D11_USAGE_DEFAULT,
                            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                            CPUAccessFlags: 0,
                            MiscFlags: 0,
                        };
                        let init = D3D11_SUBRESOURCE_DATA {
                            pSysMem: rgba.as_ptr() as *const core::ffi::c_void,
                            SysMemPitch: (tw * 4) as u32,
                            SysMemSlicePitch: 0,
                        };
                        let mut tex: Option<ID3D11Texture2D> = None;
                        self.device
                            .CreateTexture2D(&desc, Some(&init), Some(&mut tex))
                            .map_err(|e| format!("创建纹理失败：{e}"))?;
                        let tex = tex.ok_or("纹理为空")?;
                        let mut srv: Option<ID3D11ShaderResourceView> = None;
                        self.device
                            .CreateShaderResourceView(&tex, None, Some(&mut srv))
                            .map_err(|e| format!("创建纹理视图失败：{e}"))?;
                        let srv = srv.ok_or("纹理视图为空")?;
                        self.textures.insert(
                            *id,
                            TextureEntry { _tex: tex, srv, _size: [tw as u32, th as u32] },
                        );
                    }
                    Some([x, y]) => {
                        // 局部更新（字体图集增量）
                        let Some(entry) = self.textures.get(id) else {
                            continue;
                        };
                        let rect = D3D11_BOX {
                            left: x as u32,
                            top: y as u32,
                            front: 0,
                            right: (x + tw) as u32,
                            bottom: (y + th) as u32,
                            back: 1,
                        };
                        self.context.UpdateSubresource(
                            &entry._tex,
                            0,
                            Some(&rect),
                            rgba.as_ptr() as *const core::ffi::c_void,
                            (tw * 4) as u32,
                            0,
                        );
                    }
                }
            }
        }
        for id in &delta.free {
            self.textures.remove(id);
        }
        Ok(())
    }

    /// 绘制一帧并 Present。`capture` 为 true 时返回回读的截图像素（review 截图用）。
    pub fn paint(
        &mut self,
        pixels_per_point: f32,
        primitives: &[ClippedPrimitive],
        textures_delta: &TexturesDelta,
        capture: bool,
    ) -> Result<Option<ColorImage>, String> {
        self.apply_textures(textures_delta)?;
        if self.width == 0 || self.height == 0 {
            return Ok(None);
        }
        let Some(rtv) = self.rtv.clone() else {
            return Ok(None);
        };

        // 合并所有 mesh 到单个 VB/IB，记录每个 primitive 的绘制范围
        let mut vertices: Vec<Vertex> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        let mut cmds: Vec<DrawCmd> = Vec::new();
        for cp in primitives {
            let Primitive::Mesh(mesh) = &cp.primitive else {
                continue;
            };
            if mesh.indices.is_empty() || mesh.vertices.is_empty() {
                continue;
            }
            let vertex_offset = vertices.len() as i32;
            vertices.extend(mesh.vertices.iter().map(|v| Vertex {
                pos: [v.pos.x, v.pos.y],
                uv: [v.uv.x, v.uv.y],
                color: v.color.to_array(),
            }));
            let index_offset = indices.len() as u32;
            indices.extend_from_slice(&mesh.indices);
            let clip = cp.clip_rect;
            let l = (clip.min.x * pixels_per_point).round().clamp(0.0, self.width as f32) as i32;
            let t = (clip.min.y * pixels_per_point).round().clamp(0.0, self.height as f32) as i32;
            let r = (clip.max.x * pixels_per_point).round().clamp(0.0, self.width as f32) as i32;
            let b = (clip.max.y * pixels_per_point).round().clamp(0.0, self.height as f32) as i32;
            cmds.push(DrawCmd {
                index_offset,
                index_count: mesh.indices.len() as u32,
                vertex_offset,
                clip: [l, t, r, b],
                texture: mesh.texture_id,
            });
        }

        let vb_bytes = vertices.len() * std::mem::size_of::<Vertex>();
        let ib_bytes = indices.len() * std::mem::size_of::<u32>();
        self.ensure_buffers(vb_bytes.max(4), ib_bytes.max(4))?;

        unsafe {
            // 上传常量：屏幕逻辑尺寸（点）
            {
                let mut mapped: D3D11_MAPPED_SUBRESOURCE = std::mem::zeroed();
                self.context
                    .Map(
                        &self.cbuffer,
                        0,
                        D3D11_MAP_WRITE_DISCARD,
                        0,
                        Some(&mut mapped),
                    )
                    .map_err(|e| format!("映射常量缓冲失败：{e}"))?;
                let screen = [
                    self.width as f32 / pixels_per_point,
                    self.height as f32 / pixels_per_point,
                    0.0f32,
                    0.0f32,
                ];
                std::ptr::copy_nonoverlapping(
                    screen.as_ptr() as *const u8,
                    mapped.pData as *mut u8,
                    16,
                );
                self.context.Unmap(&self.cbuffer, 0);
            }
            // 上传顶点/索引
            if !vertices.is_empty() {
                let vb = self.vb.clone().ok_or("顶点缓冲为空")?;
                let mut mapped: D3D11_MAPPED_SUBRESOURCE = std::mem::zeroed();
                self.context
                    .Map(&vb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))
                    .map_err(|e| format!("映射顶点缓冲失败：{e}"))?;
                std::ptr::copy_nonoverlapping(
                    vertices.as_ptr() as *const u8,
                    mapped.pData as *mut u8,
                    vb_bytes,
                );
                self.context.Unmap(&vb, 0);
            }
            if !indices.is_empty() {
                let ib = self.ib.clone().ok_or("索引缓冲为空")?;
                let mut mapped: D3D11_MAPPED_SUBRESOURCE = std::mem::zeroed();
                self.context
                    .Map(&ib, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))
                    .map_err(|e| format!("映射索引缓冲失败：{e}"))?;
                std::ptr::copy_nonoverlapping(
                    indices.as_ptr() as *const u8,
                    mapped.pData as *mut u8,
                    ib_bytes,
                );
                self.context.Unmap(&ib, 0);
            }

            self.context
                .OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
            self.context.ClearRenderTargetView(&rtv, &[0.0, 0.0, 0.0, 0.0]);
            let vp = D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: self.width as f32,
                Height: self.height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            self.context.RSSetViewports(Some(&[vp]));
            self.context.RSSetState(&self.rasterizer);
            self.context
                .OMSetBlendState(&self.blend, Some(&[0.0, 0.0, 0.0, 0.0]), 0xffff_ffff);
            self.context.IASetInputLayout(&self.input_layout);
            self.context
                .IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.context.VSSetShader(&self.vs, None);
            self.context.PSSetShader(&self.ps, None);
            self.context
                .VSSetConstantBuffers(0, Some(&[Some(self.cbuffer.clone())]));
            self.context.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            if let Some(vb) = &self.vb {
                let stride = std::mem::size_of::<Vertex>() as u32;
                let offset = 0u32;
                self.context.IASetVertexBuffers(
                    0,
                    1,
                    Some(&Some(vb.clone())),
                    Some(&stride),
                    Some(&offset),
                );
            }
            if let Some(ib) = &self.ib {
                self.context
                    .IASetIndexBuffer(ib, DXGI_FORMAT_R32_UINT, 0);
            }

            for cmd in &cmds {
                let [l, t, r, b] = cmd.clip;
                if r <= l || b <= t {
                    continue;
                }
                let rect = RECT { left: l, top: t, right: r, bottom: b };
                self.context.RSSetScissorRects(Some(&[rect]));
                if let Some(tex) = self.textures.get(&cmd.texture) {
                    self.context.PSSetShaderResources(0, Some(&[Some(tex.srv.clone())]));
                } else {
                    // 纹理尚未上传：跳过该 primitive，避免采样未绑定资源
                    continue;
                }
                self.context.DrawIndexed(
                    cmd.index_count,
                    cmd.index_offset,
                    cmd.vertex_offset,
                );
            }
            // 解绑 SRV，避免下一帧资源覆盖时仍有引用
            self.context.PSSetShaderResources(0, Some(&[None]));

            let screenshot = if capture {
                self.capture_backbuffer()
            } else {
                None
            };

            let hr = self.swap_chain.Present(1, 0);
            if hr.is_err() {
                crate::platform::warn_log(&format!("交换链 Present 失败: {hr:?}"));
            }
            Ok(screenshot)
        }
    }

    fn capture_backbuffer(&mut self) -> Option<ColorImage> {
        unsafe {
            let back: ID3D11Texture2D = self.swap_chain.GetBuffer(0).ok()?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            back.GetDesc(&mut desc);
            let staging_desc = D3D11_TEXTURE2D_DESC {
                Width: desc.Width,
                Height: desc.Height,
                MipLevels: 1,
                ArraySize: 1,
                Format: desc.Format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut staging: Option<ID3D11Texture2D> = None;
            self.device
                .CreateTexture2D(&staging_desc, None, Some(&mut staging))
                .ok()?;
            let staging = staging?;
            self.context.CopyResource(&staging, &back);
            let mut mapped: D3D11_MAPPED_SUBRESOURCE = std::mem::zeroed();
            self.context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .ok()?;
            let w = desc.Width as usize;
            let h = desc.Height as usize;
            let mut pixels = Vec::with_capacity(w * h);
            let pitch = mapped.RowPitch as usize;
            for y in 0..h {
                let row = std::slice::from_raw_parts(
                    (mapped.pData as *const u8).add(y * pitch),
                    w * 4,
                );
                for px in row.chunks_exact(4) {
                    pixels.push(egui::Color32::from_rgba_premultiplied(
                        px[2], px[1], px[0], px[3],
                    ));
                }
            }
            self.context.Unmap(&staging, 0);
            Some(ColorImage { size: [w, h], pixels })
        }
    }
}
