# 构建与发行说明

发行前须核对六个平台分支的版本号和签名配置，不能假定历史分支已经一致。普通版和无障碍版的应用标识、程序名称、内部目录、存档路径、原生资源格式和签名身份应保持相同；无障碍版只启用 `accessibility` feature。为了让同一发行版能同时提供两种包，附件文件名分别使用普通版名称和带 `-accessibility` 后缀的名称。

完整依赖、主机差异、可选环境变量、代理和本地素材测试前提见[构建环境](build-environments.md)。定时合并结果与测试是否通过分别核对，见[上游同步](upstream-sync.md)。

## 本地构建

Windows 和 Android 的本地构建用于自测、后台安装及验证打包结构。正式发行附件由 GitHub 工作流构建、签名并直接上传；不得用旧本地产物手动补齐发行版。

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

Linux、macOS、iOS 和 Switch 保留各分支的原生工具链与打包脚本。CI 的 `Accessibility contracts` 工作流会先执行 `cargo fix --bin clannad-remake -p clannad-remake`，再运行共享无障碍测试和原生输入事务检查。原生构建、签名检查与实际窗口、朗读、触摸、手柄、震动验证分别记录，不能以编译成功代替玩家流程。Switch 的 TTS 无声是已知例外。

## 输入与系统对话框

所有需要填写文本的入口使用系统标准模态输入对话框，包含标题、说明、编辑框、确认和取消。Android 使用 `AlertDialog`，Windows 使用 WinForms 模态窗口，Linux 使用 zenity/kdialog，macOS/iOS 使用 UIKit/AppKit 系统对话框，Switch 使用 libnx 软件键盘。输入对话框打开时暂停游戏自己的焦点与手势，确认后只回填对应页面模型，取消则恢复原焦点。

## 发行检查

发布前必须核对：普通版和无障碍版的版本号、application ID/程序名、包内目录和存档路径相同；附件名是唯一的；Windows ZIP 结构、Android v2/v3/v4 签名、CMS、16 KiB 对齐、Tolk 配置字节和原生资源哈希均通过；六分支 CI 和本地全页面回归无失败。草稿发行版只能在这些检查完成后删除，正式标签必须与已经核对的源码版本相符，不能继续沿用旧的 `v2.2.0` 标签。

上游已将 macOS、iPad 和 Switch 调整为各平台的独立手动工作流。正式发布仍通过工作流完成这些平台的普通版和无障碍版，并核对同一发行版的附件清单；“手动触发工作流”不等于手动上传文件。合并默认协调器的成功结果也不能当作六个平台都已经完成。
