# 内嵌软件 OpenGL（Windows 7 兼容）

- 文件：`opengl32sw.dll`（构建时通过 `include_bytes!` 内嵌进 `W11Upgrade.exe`）
- 来源：Qt 官方预编译 llvmpipe 包 `opengl32sw-64-mesa_11_2_2-signed.7z`
  - https://download.qt.io/development_releases/prebuilt/llvmpipe/windows/
- 版本：Mesa 11.2.2 / llvmpipe（报告 `OpenGL 3.0 Mesa 11.2.2`，`GLSL 1.30`）
- SHA256：`bca15d37fdd6dcec34a01459f7710a572b9eb7f6f8b5d382a8d66c65d65b16d5`
- 用途：Windows 7 默认只有 GDI Generic OpenGL 1.1，而 egui_glow 需要 OpenGL 2.0+；
  程序在 Windows 7（build < 9200）启动时将该 DLL 释放到 exe 同目录并命名为 `opengl32.dll`，
  由 Windows 应用目录优先加载，随后以子进程重启界面，保证无显卡驱动的 Win7 也能渲染。
- 依赖：仅导入 Windows 7 自带系统 DLL（KERNEL32/USER32/GDI32/ADVAPI32/SHELL32/imagehlp），
  已对照 Windows 7 SP1 x64 实际 DLL 导出表验证无缺失导出。
