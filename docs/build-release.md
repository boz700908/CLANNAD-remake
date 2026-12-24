# 构建与发行说明

六个平台分支使用同一版本号和同一仓库发布者签名。普通版和无障碍版的应用标识、程序名称、内部目录、存档路径、原生资源格式和签名身份相同；无障碍版只启用 `accessibility` feature。为了让同一发行版能同时提供两种包，附件文件名分别使用普通版名称和带 `-accessibility` 后缀的名称。

## 本地构建

Windows 使用 `tools/package.py`：

```powershell
python tools/package.py --profile release --target x86_64-pc-windows-msvc --signing-config <signing.json>
python tools/package.py --accessibility --profile release --target x86_64-pc-windows-msvc --signing-config <signing.json>
```

安卓使用 `packaging/android/build.py`。需要 Android SDK、NDK、JDK 及媒体构建工具；缓存可由当前源码生成，不要求拥有作者的本机缓存。完整依赖与环境设置见[构建环境](build-environments.md)。以下路径应替换为自己的签名配置：

```powershell
python packaging/android/build.py --profile android --release-key --signing-config D:\private\signing.json
python packaging/android/build.py --profile android --accessibility --release-key --signing-config D:\private\signing.json
```

Linux、macOS、iOS 和 Switch 保留各分支的原生工具链与打包脚本。CI 的 `Accessibility contracts` 工作流会先执行 `cargo fix --bin clannad-remake -p clannad-remake`，再运行共享无障碍测试；各分支原生工作流负责目标编译与打包检查。系统窗口、实际朗读、音频、触摸、手柄和震动仍须另行实测，不能由 CI 编译通过推断。Switch 的 TTS 无声是已知例外。

## 输入与系统对话框

所有需要填写文本的入口使用系统标准模态输入对话框，包含标题、说明、编辑框、确认和取消。Android 使用 `AlertDialog`，Windows 使用 WinForms 模态窗口，Linux 使用 zenity/kdialog，macOS/iOS 使用 UIKit/AppKit 系统对话框，Switch 使用 libnx 软件键盘。输入对话框打开时暂停游戏自己的焦点与手势，确认后只回填对应页面模型，取消则恢复原焦点。

## 发行检查

发布前必须核对：普通版和无障碍版的版本号、application ID/程序名、包内目录和存档路径相同；附件名是唯一的；Windows ZIP 结构、Android v2/v3/v4 签名、CMS、16 KiB 对齐、Tolk 配置字节和原生资源哈希均通过；六分支 CI 和本地全页面回归无失败。草稿发行版只能在这些检查完成后删除。正式标签须匹配六分支实际源码版本；本轮上游版本为 `2.2.1`，对应 `v2.2.1`，不得重新使用已有的旧标签。
