# 构建与发行说明

先按 [构建环境与可复现条件](build-environments.md) 安装依赖、选择平台分支并设置实际路径。下方仅为打包摘要，各分支脚本参数不同。正式发行需核对六个平台版本，不能据此假定当前分支已经一致。普通版和无障碍版须保持应用标识、程序名称、内部目录、存档路径和签名身份相同；无障碍版启用 `accessibility` feature，附件名加 `-accessibility`。

## 本地构建

Windows 使用 `tools/package.py`：

```powershell
python tools/package.py --profile release --target x86_64-pc-windows-msvc --signing-config <signing.json>
python tools/package.py --accessibility --profile release --target x86_64-pc-windows-msvc --signing-config <signing.json>
```

安卓在 `android_platform` 使用 `packaging/android/build.py`。需要 SDK 35、Build Tools 35.0.0、NDK 27.2.12479018、JDK 17、Pillow、FFmpeg 和 helper 构建环境。缓存可自动生成，正式包须提供自己的签名配置：

```powershell
python packaging/android/build.py --profile android --release-key --signing-config <signing.json>
python packaging/android/build.py --profile android --accessibility --release-key --signing-config <signing.json>
```

Linux、macOS、iOS 和 Switch 保留各分支的原生工具链与打包脚本。CI 的 `Accessibility contracts` 工作流会先执行 `cargo fix --bin clannad-remake -p clannad-remake`，再运行共享无障碍测试；原生工作流负责目标平台的窗口、音频、触摸、手柄、震动和签名检查。Switch 的 TTS 无声是已知例外。

## 输入与系统对话框

所有需要填写文本的入口使用系统标准模态输入对话框，包含标题、说明、编辑框、确认和取消。Android 使用 `AlertDialog`，Windows 使用 WinForms 模态窗口，Linux 使用 zenity/kdialog，macOS/iOS 使用 UIKit/AppKit 系统对话框，Switch 使用 libnx 软件键盘。输入对话框打开时暂停游戏自己的焦点与手势，确认后只回填对应页面模型，取消则恢复原焦点。

## 发行检查

发布前必须核对：普通版和无障碍版的版本号、application ID/程序名、包内目录和存档路径相同；附件名是唯一的；Windows ZIP 结构、Android v2/v3/v4 签名、CMS、16 KiB 对齐、Tolk 配置字节和原生资源哈希均通过；六分支 CI 和本地全页面回归无失败。草稿发行版只能在这些检查完成后删除，正式标签使用 `v2.2.0`。
