<p align="center">
  <img src="assets/branding/app-icon.png" width="96" height="96" alt="CLANNAD Remake">
</p>

<h1 align="center">CLANNAD Remake</h1>

<p align="center"><strong>学园篇 · After Story</strong>　从樱花坡道上的相遇开始</p>

<p align="center">
  <a href="#开始游玩">开始游玩</a>　·　<a href="#首次启动">首次启动</a>　·　<a href="#阅读与鉴赏">阅读与鉴赏</a>　·　<a href="#游戏美术">游戏美术</a>　·　<a href="#高清素材">高清素材</a>　·　<a href="#从源码构建">从源码构建</a>
</p>

**CLANNAD Remake 不包含《CLANNAD》原作的任何游戏资源文件，必须配合原版游戏使用。** 目前支持官方中文版。

这是玩家制作的非官方扩展，用 Rust 重写了剧情引擎和界面，提供重绘美术、中日双语、剧情时间线和本地成就。

> 本分支为 Nintendo Switch 实验性移植。安装步骤见 [Switch 指南](switch/README.md)，原版资源需要在电脑上预先准备。

本复刻提供普通版和无障碍版，下载见[复刻发行页](https://github.com/boz700908/CLANNAD-remake/releases)。两版只有构建 feature 和发行附件名不同，应用名称、标题 ID、数据目录、存档格式和发布者身份相同。Switch 无障碍版目前有焦点与输入反馈，但 TTS 不出声，且尚未完成真机验收。构建条件见[构建与发行说明](docs/build-release.md)。

## 开始游玩

在[发行页][game-release]找到游戏版本，下载对应平台的文件。标有 **2×** 或 **4×** 的高清美术扩展包仅用于提升重绘画质。若发行页只有高清扩展包，可先[从源码构建](#从源码构建)。

如果下载的是 `.7z.001`、`.7z.002` 等分卷，请将**同一版本、同一平台的全部分卷**放在一起，用 7-Zip 打开第一卷 `.7z.001` 解压一次。拿到完整文件后，按下表操作。

| 平台 | 安装与启动 |
| --- | --- |
| Windows 10 / 11 x64 | 完整解压 ZIP，保留 `standard.pak` 等配套文件，双击 `clannad-remake.exe`。[Windows 使用说明][windows-guide] |
| Linux x86_64 | 解压 `.tar.gz`，在解压目录运行 `./clannad-remake`。若提示没有执行权限，运行 `chmod +x clannad-remake tools/ffmpeg`。[Linux 使用说明](packaging/linux/README.txt) |
| macOS · Apple Silicon | 解压文件名以 `darwin-arm64.zip` 结尾的安装包，在 Finder 中打开 `CLANNAD.app`。此实验版采用临时签名，未经 Apple 公证。 |
| Android 7.0 及以上 · ARM64 | 将 APK 传到手机，打开并按系统提示安装。更新时使用相同签名的 APK 覆盖安装，可保留进度。 |
| iPadOS 15 及以上 · ARM64 | 下载同一次构建的未签名 IPA 和全部 `ios-arm64-resources` 分卷。自行签名安装 IPA，再从资源分卷解压出 `standard.pak`。 |

如需校验，`SHA256SUMS.txt` 用于分卷和 IPA，`ORIGINAL-SHA256SUMS.txt` 用于解压后的完整游戏包和 iPad 的 `standard.pak`。

### 首次启动

如果通过 Steam 安装，在库中右键《CLANNAD》，选择「管理 → 浏览本地文件」。打开的就是要指定的**原版游戏根目录**。请保留整个文件夹，包括 `dat`、`g00`、`mov`、`bgm`、`koe` 和 `wav`。

- **Windows / Linux / macOS**　启动 remake，在标题画面的引导中点击「选择文件夹」，指定原版游戏的位置。也可以粘贴路径，再点「检查目录」。
- **Android**　先把电脑上的整个原版游戏文件夹复制到手机上容易找到的位置。进入 remake，点「选择文件夹」，选中刚复制的目录并允许访问。
- **iPad**　在「文件」App 中把整个原版游戏文件夹放到「我的 iPad / CLANNAD」。将同版 `standard.pak` 放在旁边，或在向导中导入。若提示重新启动，请从后台关闭游戏再打开。

核验通过后自动进入游戏。下次启动会记住原版位置，iPad 固定从「我的 iPad / CLANNAD」读取。若旧版只缓存了音频，升级后请重新指定完整的原版目录。

默认直接读取原版目录。在引导中勾选「游戏资源加速」后，remake 会在后台复制所需资源，额外占用磁盘空间。请保留原版文件夹，切换原版美术时仍会用到它。

<details>
<summary>目录核验失败或需要更换原版位置</summary>

- **提示缺少资源**　确认选中的是完整安装目录。请选中包含 `dat`、`g00` 等文件夹的上一级目录。
- **只有片头音轨解析失败**　桌面和移动端可按各分支说明继续，片头将静音播放。Switch 使用严格资源核验，必须先在电脑重新准备并核验原版资源。
- **桌面端更换目录**　启动时加上 `--setup-original-audio` 可重新打开引导。位置记录保存在[存档目录](#存档位置)中的 `audio-sources.json`，无需删除存档。

</details>

## 阅读与鉴赏

第一次游玩请选择 **New Game**。 学园篇从雪原序章开始，你在对话中做出的选择会改变之后遇见的人和经历的故事。想直接进入后日谈，可以选择 **Extras → After Story**。下次启动时，从 **Load** 恢复手动或快速存档。

| 在哪里 | 可以做什么 |
| --- | --- |
| **Config → 文本与字体** | 在简体中文、日文和中日双语之间切换，分别调整两种语言的字号。[文字与声音设置](docs/settings.md) |
| **Config → 系统 → 手柄** | 用方向键或左摇杆导航，右摇杆滚动。可重新分配按键、调整摇杆死区和滚动速度，随时切回键鼠。 |
| **阅读工具条 → 历史** | 找回刚刚读过的台词，重听那句配音，或从该句继续阅读。 |
| **Timeline** | 从标题页打开剧情时间线，在一张图上查看两篇的 6,700 个场景和 310 处选择。单击看详情，双击从节点游玩。 |
| **Extras → 音乐鉴赏 / CG 鉴赏** | 重听配乐，查看同一场景的不同 CG。Extras 也收录制作人员与本地成就。 |

<details>
<summary><strong>常用操作</strong></summary>

| 桌面操作 | 默认按键 |
| --- | --- |
| 补全当前台词 / 推进下一句 | 单击或 Enter |
| 选择分支 | ↑ / ↓ 选中后按 Enter，或单击选项 |
| 回退一句 | ← 或 Backspace |
| 快速存档 / 快速读档 | F5 / F9 |
| 打开菜单 / 返回 | 右键或 Esc |
| 隐藏 / 显示对话框 | H 或空格 |
| 切换全屏 | F11 |

Android 可轻点台词推进，点选分支，用系统返回键打开菜单或返回上一级。在时间线上，单指拖动浏览，双指缩放。

</details>

### 存档位置

桌面版在正常阅读时返回标题或关闭窗口，会写入快速存档。更换设备前，请先备份整个存档目录。

- **Linux** 默认使用 `~/.local/share/clannad-remake/saves`。设置了 `XDG_DATA_HOME` 时，存档位于该目录下的 `clannad-remake/saves`。
- **Windows** 使用 `%LOCALAPPDATA%\springhill\clannad-remake\data\saves`。
- **macOS** 使用 `~/Library/Application Support/org.springhill.clannad-remake/saves`。
- **Android** 使用应用私有目录。用同一签名的 APK 覆盖安装可保留进度。
- **iPad** 在「文件」App 中打开「我的 iPad / CLANNAD / saves」。
- **Switch** NRO 使用 SD 卡上的 `switch/clannad-remake/saves/`，NSP 使用主机上的用户存档。

## 游戏美术

在 **设置 → 显示与画面 → 游戏美术** 中切换。阅读中也可以从底部工具条进入设置，两种模式共用存档，切换后从当前台词继续。

- **重绘（默认）**　使用 remake 的背景、立绘和事件 CG。标准素材随游戏提供。
- **原版**　从原版目录的 `g00` 读取美术。界面保持 16:9，4:3 原画居中完整显示，两侧留黑。Android 上若移动过原版文件夹，请按提示重新授权。

### 高清素材

高清美术扩展包仅用于「重绘」模式。**每个 ZIP 都可以独立使用**，可按需下载。完整安装选择下列一套即可。

| 下载 | 完整安装 | 下载大小 |
| --- | ---: | ---: |
| [2× 高清美术扩展包][hd-2x] | 3 个 ZIP | 约 5.68 GB |
| [4× 高清美术扩展包][hd-4x] | 10 个 ZIP | 约 19.25 GB |

进入 **设置 → 显示与画面**，点击「素材清晰度」右侧的当前画质。桌面版和 Android 可在弹窗中导入高清素材、补充缺图或切回标准画质。iOS 和 Switch 需先手动安装高清包并重启游戏，识别到素材后才会显示此项。没有匹配的高清图时，游戏会使用标准图。

- **Windows / Linux / macOS**　可一次选择多个 ZIP。游戏会校验、解压并启用，导入成功后可删除 ZIP。兼容的 2× 和 4× 可以混用，同一张图优先使用 4×。
- **Android**　一次选择同倍率、同版本的 ZIP，游戏直接读取压缩包。请保留原 ZIP，换倍率时重新选择整套文件。
- **macOS 直读模式**　也可选择「直接读取 4× ZIP」。该模式需要保留原 ZIP。

<details>
<summary>桌面端手动安装高清素材</summary>

将各 ZIP 逐个解压到对应的 `assets/`，合并同名目录。若目录不存在，可先创建。

| 运行方式 | 解压位置 |
| --- | --- |
| Windows / Linux 游戏包 | 可执行文件同级的 `assets/` |
| 从源码运行 | 仓库根目录的 `assets/` |
| macOS 应用 | `~/Library/Application Support/org.springhill.clannad-remake/assets/` |

完成后应能找到 `assets/art-upscaled/2x/manifest.json` 或 `assets/art-upscaled/4x/manifest.json`。重启游戏，在「显示与画面 → 素材清晰度」中选择高清。

</details>

## 从源码构建

按平台切换分支，再在仓库根目录执行命令。若只克隆了一个分支，请直接克隆目标分支，例如 `git clone --depth 1 --branch windows_platform https://github.com/boz700908/CLANNAD-remake.git`。

[Linux][linux] · [Windows][windows] · [Android][android] · [macOS][macos] · [iPad][ios] · [Switch][switch]

本分支的 Switch 原生构建使用单独的 devkitPro 工具链，不能用下面桌面端的裸 `cargo build` 命令代替。请按 [Switch 本地构建](switch/README.md#本地构建linux) 安装完整依赖、固定 nightly 与 rust-src；普通版运行 `bash switch/scripts/build.sh`，无障碍版附加 `--features accessibility`。

电脑和移动端构建需要 Rust 1.94+、Node.js 18+、Python 3.11+ 和 FFmpeg（含 `ffprobe`、`libvorbis` 编码器）。Node.js 用于生成时间线，FFmpeg 在构建时处理 TV 动画。桌面端还需要 CMake 编译 SDL3。直接运行源码构建的版本也需要原版游戏。

<details>
<summary><strong>Linux</strong> · x86_64</summary>

Ubuntu 需安装 `libasound2-dev`、`libxkbcommon-dev`、`libwayland-dev`、`libegl-dev` 和 `libudev-dev`。

```bash
git switch main
bash tools/build.sh build --locked
./launch.sh
```

可用 `./launch.sh --original-audio "/path/to/CLANNAD"` 指定原版目录。`--wayland` 和 `--x11` 用于选择窗口后端，`--timeline` 可直接打开时间线。打包本地开发版可运行 `python3 tools/package.py --profile debug`。

</details>

<details>
<summary><strong>Windows</strong> · x64</summary>

安装 Rust x64 MSVC 工具链、Visual Studio「使用 C++ 的桌面开发」工作负载和 Windows SDK。在 PowerShell 中运行以下命令。

```powershell
git switch windows_platform
cargo run --locked --bin clannad-remake
```

如需打包，在 MSYS2 MINGW64（含 GCC、make、curl、tar 和 xz）中运行 `bash packaging/windows/build-audio-helper.sh`。再回到 PowerShell 校验资源并生成开发版 ZIP。

```powershell
cargo run --locked --bin clannad-remake -- --verify-resources
python tools/package.py --profile debug --target x86_64-pc-windows-msvc
```

[Windows 签名说明][windows-signing]

</details>

<details>
<summary><strong>Android</strong> · ARM64</summary>

在 x86_64 Linux 上准备 JDK 17、Android SDK Platform 35、Build Tools 35.0.0、NDK r27 或更高版本、`cwebp` 和 Python 的 Pillow。SDK 默认路径为 `~/android-sdk`，也可用 `ANDROID_HOME` 和 `ANDROID_NDK_HOME` 指定路径。

```bash
git switch android_platform
rustup target add aarch64-linux-android
python3 packaging/android/build.py --debug-key
```

[构建脚本][android-build]会打印 APK 路径。连接设备后可用 `adb install -r "APK路径"` 安装。调试签名与发行签名不同，无法直接覆盖安装。使用自己的发行签名时，改用 `--release-key` 并通过 `--signing-config` 指定签名配置文件。

</details>

<details>
<summary><strong>macOS</strong> · Apple Silicon</summary>

准备 Xcode 命令行工具、Homebrew 和原生 ARM64 Python。按 [macOS 构建指南][macos-guide] 安装依赖并确认 FFmpeg 可用。

```bash
git switch macos_platform
cargo build --locked --bin clannad-remake
python3 tools/package.py --profile debug
```

[打包脚本][macos-package]将 ZIP 和含有 `CLANNAD.app` 的目录写入 `dist/`。

</details>

<details>
<summary><strong>iPad</strong> · ARM64</summary>

在装有 Xcode 的 Apple Silicon Mac 上运行以下命令。

```bash
git switch ios_platform
rustup target add aarch64-apple-ios
python3 packaging/ios/build.py
```

从 `dist/` 取出同一次构建的未签名 IPA 和 `standard.pak`，按[首次启动](#首次启动)中的 iPad 说明安装。

</details>

<details>
<summary><strong>Nintendo Switch</strong> · 实验性移植</summary>

本移植尚未完成真机验证。请先阅读 [Switch 指南][switch-guide]。在电脑上解开 `nsp-kit`，准备 Python 3、Git 和 FFmpeg，再从工具包目录运行以下命令。

```bash
bash make-data.sh
python3 prepare-original.py "/path/to/CLANNAD" original
```

NRO 和精简 NSP 使用 SD 卡上 `switch/clannad-remake/` 下并排的 `data/` 与 `original/`。完整 NSP 已包含 remake 数据，仍需准备 `original/`。若旧目录缺少原版资源，请保留旧目录备份并用新版脚本重新生成。

</details>

## 重制版的画面与系统设计

重绘保留了原作的取景和人物神态。初遇渚的坡道上，晨光穿过粉白的樱花，路面上的树影泛着蓝紫色。

- **对白与原声**　中日双语对白上下排在同一个对话框里。你可以把更熟悉的语言放在下方作为主文本，分别调整两种文字的字号。想再听一遍某句对白时，点开历史记录，就能重听那一句的原作配音。
- **分支与回溯**　两条路线汇入同一段剧情时，时间线上只画一个场景，却会分别记住你从哪条路来到这里。回到先前的选择，试试另一个回答，原先走过的路线仍会留在图上。
- **标题与收藏**　故事里收集到的光玉会在标题画面的树下逐颗亮起。音乐室可以只列出旅途中听过的曲子，CG 鉴赏也会记住同一场景中你看过的不同画面。

## 贡献者与致谢

- **[boz700908](https://github.com/boz700908)**　无障碍适配、交互方案与测试

- **makabaka11（Retr0）**　iPad 移植与打包
- **niceboat0**　Nintendo Switch 移植、手柄与存档支持
- **GTA5-NX**　Switch 启动与资源加载优化
- **AlbireoSaya**　Apple Silicon Mac 移植与打包
- **okasakinagi（岡崎凪）**　原版存档、成就与鉴赏进度导入
- **zjz1012（Zhimiao）**　Android 掌机手柄与双屏适配

感谢持续做种、分享游戏和高清素材的玩家。

欢迎参与改进，详见[贡献指南](CONTRIBUTING.md)。

## 免责声明

本项目由玩家制作，与原作发行方无隶属关系。原作及 TV 动画的角色、美术、文字、音乐、配音、影像和标识等权利归各自权利人所有。请支持正版《CLANNAD》。

[game-release]: https://github.com/MuRongxin/CLANNAD-remake/releases
[hd-2x]: https://github.com/MuRongxin/CLANNAD-remake/releases/tag/art-2x-20261214
[hd-4x]: https://github.com/MuRongxin/CLANNAD-remake/releases/tag/art-4x-20261214
[linux]: https://github.com/MuRongxin/CLANNAD-remake/tree/main
[windows]: https://github.com/MuRongxin/CLANNAD-remake/tree/windows_platform
[android]: https://github.com/MuRongxin/CLANNAD-remake/tree/android_platform
[macos]: https://github.com/MuRongxin/CLANNAD-remake/tree/macos_platform
[windows-guide]: https://github.com/MuRongxin/CLANNAD-remake/blob/windows_platform/docs/windows.md
[windows-signing]: https://github.com/MuRongxin/CLANNAD-remake/blob/windows_platform/docs/windows-signing.md
[android-build]: https://github.com/MuRongxin/CLANNAD-remake/blob/android_platform/packaging/android/build.py
[macos-package]: https://github.com/MuRongxin/CLANNAD-remake/blob/macos_platform/tools/package.py
[ios]: https://github.com/MuRongxin/CLANNAD-remake/tree/ios_platform
[switch]: https://github.com/MuRongxin/CLANNAD-remake/tree/switch_platform
[macos-guide]: https://github.com/MuRongxin/CLANNAD-remake/blob/macos_platform/packaging/macos/README.md
[switch-guide]: https://github.com/MuRongxin/CLANNAD-remake/blob/switch_platform/switch/README.md


## 构建与发行

普通版和无障碍版使用相同的应用标识、版本号、程序名、包内目录、签名身份和存档位置；无障碍版只启用 `accessibility` feature。发行附件文件名加 `-accessibility` 以便同时提供两版。Windows 使用 `tools/package.py --profile release`，安卓使用 `packaging/android/build.py --profile android --release-key`；无障碍版追加 `--accessibility`。六个平台构建、系统对话框和发行检查见 [`docs/build-release.md`](docs/build-release.md)。
