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


## 六平台双版本工作流

最终发布使用 main 上最新的 `.github/workflows/release.yml`。计划阶段分别固定六个分支的一个 SHA，再为每个平台构建普通版和无障碍版，共十二个矩阵任务。两版必须来自同一提交。所有平台的版本必须与标签匹配；落后的平台会明确报错，不能省略它以继续发布。

旧标签中的 YAML 不会因 main 的 Python 协调器更新而自动获得新的矩阵或依赖。当前工作流显式设置 `RELEASE_PROTOCOL=dual-v1`，旧启动器会在编译前失败。工作流同样显式设置 `RELEASE_PLATFORM`、`RELEASE_EDITION`、`RELEASE_TAG`、`RELEASE_SOURCES` 与 `RELEASE_ID`；本地单独运行协调器也必须提供其对应值，不能省略版本选择而依赖默认普通版。

Windows、Android 继续调用各分支的原生打包脚本。Linux、macOS 先构建对应 feature，再用原生打包器。macOS 保留自签应用和解包验证。iOS 继续构建静态库与原生系统界面，并提供由侧载工具重签的 IPA。Switch 继续使用 devkitPro 容器和原有 NRO/NSP 套件脚本；不提供设备密钥。容器参数 `CLANNAD_ACCESSIBILITY=0/1` 选择普通/无障碍构建，旧独立 Switch 工作流不设置它时保持既有无障碍构建行为。

构建主机依赖在工作流按平台安装：Linux 音频/窗口库、Windows MinGW 与 osslsigncode、Android JDK 17/SDK 35/NDK 27.2、Apple ARM64 Rust 目标及 SevenZip/OpenSSL/FFmpeg、Switch devkitPro 和固定源码版本的 NSP helper。额外本机条件见[构建环境](build-environments.md)，不要把本机环境变量或缓存当成未说明的前提。

所有最终载荷（APK、IPA、分卷）由现有签名工具生成 CMS `.sig`、`.sha256` 和公开证书。签名验证后才上传，再核对 GitHub 的 SHA256。缺任一平台、任一版、签名侧件、连续分卷或固定 SHA 时不能发布。附件 API 分页读取，避免漏掉第一百项之后的签名和分卷。

每个平台/版本保留独立的 `ORIGINAL-SHA256SUMS-*.txt`，因为两版 iOS 的正确内部资源都叫 `standard.pak`，不能为了合并清单而改包内文件名。全发行的 `SHA256SUMS.txt` 覆盖所有载荷、签名、公开证书和这些原包清单。私钥、密码、P12/PFX 和临时签名配置不能进入输出目录。

GitHub.com 当前支持 `job.workflow_sha`：它指向被调用工作流本身的提交；Apple 独立工作流不能改用调用者的 `github.sha`。配套使用 `job.workflow_repository` 签出同一个仓库。GitHub Enterprise Server 尚不支持这些上下文，本仓库工作流运行于 GitHub.com。[官方上下文说明](https://docs.github.com/en/actions/reference/workflows-and-actions/contexts#job-context)。

协调器离线回归：`python -m unittest discover -s .github/ci -p "test_release*.py" -v`。它使用微小合成文件执行真实 ZIP/7z 分卷和模拟附件存储，覆盖十二个包、分页、中断恢复、签名侧件和源固定；不替代原生编译、系统签名、实际设备朗读和玩家流程核验。
