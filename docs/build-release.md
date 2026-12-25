# 构建与发行说明

六个平台分支使用同一版本号和同一仓库发布者签名。普通版和无障碍版的应用标识、程序名称、内部目录、存档路径、原生资源格式和签名身份相同；无障碍版只启用 `accessibility` feature。为了让同一发行版能同时提供两种包，附件文件名分别使用普通版名称和带 `-accessibility` 后缀的名称。

## 本地构建

Windows 使用 `tools/package.py`：

```powershell
python tools/package.py --profile release --target x86_64-pc-windows-msvc --signing-config <signing.json>
python tools/package.py --accessibility --profile release --target x86_64-pc-windows-msvc --signing-config <signing.json>
```

安卓使用 `packaging/android/build.py`。需要 Android SDK、NDK、JDK 和当前资源缓存：

```powershell
python packaging/android/build.py --profile android --release-key
python packaging/android/build.py --profile android --accessibility --release-key
```

Linux、macOS、iOS 和 Switch 保留各分支的原生工具链与打包脚本。CI 的 `Accessibility contracts` 工作流会执行 `cargo fix --bin clannad-remake -p clannad-remake` 和共享无障碍测试。iOS 主机依赖、Xcode/SDK 检查、与 CI 相同的环境变量、默认 Cargo 输出目录限制和两版打包命令见 [iPad 构建指南](../packaging/ios/README.md)。iOS 原生工作流会实际编译 Rust 并链接 UIKit 宿主，但不签名、不上传缺少媒体的测试 IPA；真实设备的朗读、触摸、原生窗口、音效及震动仍须单独验证。Switch 的 TTS 无声是已知例外。

## 输入与系统对话框

所有需要填写文本的入口使用系统标准模态输入对话框，包含标题、说明、编辑框、确认和取消。Android 使用 `AlertDialog`，Windows 使用 WinForms 模态窗口，Linux 使用 zenity/kdialog，macOS/iOS 使用 UIKit/AppKit 系统对话框，Switch 使用 libnx 软件键盘。输入对话框打开时暂停游戏自己的焦点与手势，确认后只回填对应页面模型，取消则恢复原焦点。

## 发行检查

发布前必须核对：普通版和无障碍版的版本号、application ID/程序名、包内目录和存档路径相同；附件名是唯一的；Windows ZIP 结构、Android v2/v3/v4 签名、CMS、16 KiB 对齐、Tolk 配置字节和原生资源哈希均通过；六分支 CI 和本地全页面回归无失败。草稿发行版只能在这些检查完成后删除，正式标签使用 `v` 加六个分支一致的 `Cargo.toml` 版本号。
