CLANNAD 重制版 · Windows 便携版

在 Windows 10 或 11 x64 上，将整个 ZIP 解压到同一个文件夹，双击 clannad-remake.exe 开始游戏。可以使用中文目录名。游戏离线运行，优先使用 DirectX 12，设备初始化失败时尝试 Vulkan。声音通过 Windows 的默认音频设备播放。

首次启动

先准备好《CLANNAD》原版游戏。在标题画面点击「选择文件夹」，指定原版游戏的位置。也可粘贴路径后点「检查目录」。如果是 Steam 安装，在库里右键《CLANNAD》，选择「管理」→「浏览本地文件」，即可找到目录。

核验通过后自动进入游戏并记住位置。默认直接读取原版目录。想在游玩时把必要资源复制到重制版目录，可在选择目录前勾选「游戏资源加速」。请预留约 2 GiB 空间。中途退出后，下次启动会重新尝试复制。

请保留 EXE、standard.pak 和 tools/ffmpeg.exe 的相对位置。读取片头音轨所需的工具已随包提供。

在「Config → 显示与画面 → 游戏美术」可随时切换「重绘」和「原版」。原版模式从原版游戏目录读取背景、立绘和事件 CG，4:3 原画居中显示，两侧留黑。请保留原版目录中的 g00 文件夹。两种模式共用存档，高清扩展包用于重绘模式。

在「Config → 显示与画面」点击「素材清晰度」右侧的当前画质，在弹窗内导入一个或多个高清 ZIP、切换标准/高清、补充缺图或升级至 4×。程序会校验并自动解压到 `%LOCALAPPDATA%\springhill\clannad-remake\data\assets\art-upscaled\imported`，成功后立即启用。逐张优先使用 4×、2× 和标准图；已有 4× 不会被 2× 覆盖。

**手动安装**仍可使用。把下载的高清 ZIP 解压到可执行文件旁的 `assets/`（源码开发版为仓库根目录下的 `assets/`），合并同名目录后重启游戏。例如 4× 清单应位于 `assets/art-upscaled/4x/manifest.json`。

回车或单击推进，右键或 Esc 打开菜单，F5 快速存档，F9 快速读档，F11 切换全屏。存档和设置保存在 %LOCALAPPDATA%\springhill\clannad-remake\data\saves。

Windows  11 的智能应用控制（Smart App Control）大概率会阻止程序运行，可以这样解决：
打开 Windows 安全中心，进入“应用和浏览器控制” ，找到 “智能应用控制设置”，将其关闭；
被阻止是因为ta不认可我的自签名证书，觉得程序有风险；（其实没有）；
如果你确定自己不需要 Windows Defender 的安全防护，你还可以把 windows Defender 也关了；
