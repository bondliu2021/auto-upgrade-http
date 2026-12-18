# 内嵌中文字体（Noto Sans SC）

- 文件：
  - `fonts/NotoSansSC-Regular.otf`（SHA256 `faa6c9df652116dde789d351359f3d7e5d2285a2b2a1f04a2d7244df706d5ea9`）
  - `fonts/NotoSansSC-Bold.otf`（SHA256 `c6cb5a93abaa9edc8ee7463b7ebb7f42d618d40e6ed2f7a5371c97b0b64767c0`）
- 来源：<https://github.com/notofonts/noto-cjk> 的 `Sans/SubsetOTF/SC/`（Noto Sans SC，简体中文子集，31,036 字形）
- 许可证：SIL Open Font License 1.1，见 `fonts/OFL.txt`
- 用途：通过 `include_bytes!` 内嵌进 `W11Upgrade.exe`，作为中文/全角标点及拉丁字形的兜底字体；Windows 7 无论是否安装微软雅黑/中文字体，界面中文都不会显示为方块（tofu）。拉丁字符优先使用系统 Segoe UI/Consolas（若存在），中文/全角标点由内嵌 Noto Sans SC Regular/Bold 渲染；不需要任何外部字体文件。
