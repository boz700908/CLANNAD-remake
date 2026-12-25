# 构建环境与可复现条件

本文根据脚本核对依赖，不表示所有主机组合已经实测。先检查 `git branch --show-current`，再从仓库根目录执行对应平台命令。各分支的打包脚本不同：Android 分支的 tools/package.py 不接受 Windows 分支的 --target 参数。切换分支前保留自己的未提交修改。

## 共用前提

需要 Git、Rust/rustup、Python **3.11+**（脚本使用 tomllib）、Node.js **18+**、FFmpeg 和 ffprobe。桌面 SDL 源码构建还需要 CMake（建议 3.24+）和相应的 C/C++ 构建工具；使用 Ninja 时也须将其加入 PATH。构建脚本无条件调用 Node.js 生成时间线布局，不能因为不是 iOS 构建而省略 Node.js。Rust 最低版本读取当前分支 Cargo.toml 的 rust-version，依赖使用 Cargo.lock；不要通过删除锁文件或 cargo update 绕过错误。Windows 的 build.rs 调用 python，其他主机调用 python3，仅安装 Python 启动器不够。

```text
git --version
rustc --version
cargo --version
rustup target list --installed
python --version
node --version
cmake --version
ninja --version
ffmpeg -version
ffprobe -version
ffmpeg -hide_banner -encoders
```

Linux/macOS 的示例 Python 命令按实际使用 python3。FFmpeg 需要 MJPEG、libvorbis 编码能力；精简安装未必具备。首次构建从仓库中已有片尾文件生成 .build-deps/tv-ending，需要写权限和额外空间。SDK、编译缓存、音频 helper、签名私钥、个人镜像和环境变量不会随 clone 安装。预留源码、编译中间文件、媒体缓存和打包副本的空间，不能只按最终 ZIP/APK 大小计算。

## Windows：windows_platform

安装 Visual Studio 2022 Build Tools 的“使用 C++ 的桌面开发”、MSVC x64 编译器和 Windows SDK。从 Developer PowerShell for VS 2022 或同等编译环境运行，只有 Rust 而没有链接器不能构建：

若没有可用的 CMake/Ninja，可通过当前 Python 安装。仅出现“Requirement already satisfied”不代表命令已在 PATH；从 Python 查询脚本目录后，给当前 PowerShell 显式添加：

```powershell
python -m pip install --user cmake==3.31.6 ninja==1.13.2
$developmentScripts = python -c "import sysconfig; print(sysconfig.get_path('scripts', 'nt_user'))"
$env:PATH = "$developmentScripts;$env:PATH"
cmake --version
ninja --version
```

也可使用 Visual Studio 或系统安装的对应工具，只要当前进程能找到。已启动的 Cargo 不会自动获得另一个窗口修改的 PATH，修正后应重新运行构建。

```powershell
rustup target add x86_64-pc-windows-msvc
cargo build --locked --bin clannad-remake --features accessibility
cargo test --locked --lib --bin clannad-remake --features accessibility -- --test-threads=1
```

普通版省略 feature。以上开发构建无需发行私钥。正式 ZIP 还需要 MSYS2 MINGW64 的 make、curl、tar、xz、diffutils、mingw-w64-x86_64-gcc、mingw-w64-x86_64-osslsigncode、mingw-w64-x86_64-openssl。在 MSYS2 MINGW64 执行：

```bash
bash packaging/windows/build-audio-helper.sh
```

回到 MSVC PowerShell，确保其 PATH 可找到上述 openssl 和 osslsigncode，或用 OSSLSIGNCODE 指定后者。以下签名路径必须替换为自己实际拥有的文件：

```powershell
python tools/package.py --profile release --target x86_64-pc-windows-msvc --signing-config D:\private\signing.json
python tools/package.py --profile release --target x86_64-pc-windows-msvc --accessibility --signing-config D:\private\signing.json
```

脚本选择与二进制匹配的 standard.pak。Tolk DLL 保持嵌入，byctrl.conf、ZDSRAPI.ini 外置供修改。不能以旧包或另一 feature 的资源手动拼装新包。

## Android：android_platform

需要 JDK **17**（java/javac/keytool 在 PATH）、Android SDK Command-line Tools、platform android-35、Build Tools 35.0.0、NDK 27.2.12479018、Rust aarch64-linux-android target 和 Pillow：

```text
python -m pip install Pillow
rustup target add aarch64-linux-android
sdkmanager "platforms;android-35" "build-tools;35.0.0" "ndk;27.2.12479018"
```

sdkmanager 不在 PATH 时，执行自己 SDK 的 cmdline-tools/latest/bin/sdkmanager，Windows 为 .bat；首次安装接受 SDK 许可。PowerShell 路径示例必须改成自己的实际安装位置：

```powershell
$env:JAVA_HOME = 'C:\Program Files\Java\jdk-17'
$env:PATH = "$env:JAVA_HOME\bin;$env:PATH"
$env:ANDROID_HOME = 'D:\Android\Sdk'
$env:ANDROID_NDK_HOME = "$env:ANDROID_HOME\ndk\27.2.12479018"
```

Bash 对应 export JAVA_HOME、ANDROID_HOME、ANDROID_NDK_HOME，并将 JAVA_HOME/bin 加入 PATH。SDK 查找顺序是 ANDROID_HOME、ANDROID_SDK_ROOT、~/android-sdk；不指定 NDK 时选择 SDK 内最高版本，可能与 CI 不同，可复现构建需显式指定版本。

helper 首次构建还需要 Bash、GNU make、curl、tar、xz、sha256sum 和 NDK 编译器。Linux 是 CI 已使用的路径；Windows 需可用的 POSIX 构建环境，只有 Android Studio/Git Bash 不保证有 make。可选的预编译 helper 见下表，不能假定读者拥有本机缓存。

```text
python packaging/android/build.py --profile dev --debug-key --accessibility
python packaging/android/build.py --profile android --release-key --signing-config /actual/private/signing.json
python packaging/android/build.py --profile android --release-key --accessibility --signing-config /actual/private/signing.json
```

第一条是个人调试签名，不能覆盖发行签名安装。后两条需要私钥。脚本默认使用发行签名，省略 --debug-key 并不是免配置的开发构建。除 Rust 编译外，还需核对 Java 编译、packaging/android/tests/check.py、SDK zipalign 和 apksigner 的结果。

## Linux：main

Ubuntu/Debian 示例，其他发行版安装相应开发包：

```bash
sudo apt-get update
sudo apt-get install build-essential pkg-config python3 ffmpeg libasound2-dev libxkbcommon-dev libwayland-dev libegl-dev libudev-dev zenity curl xz-utils p7zip-full openssl
bash tools/build.sh build --locked --features accessibility
bash tools/build.sh test --locked --lib --bin clannad-remake --features accessibility -- --test-threads=1
bash tools/build.sh build --locked --release --features accessibility
python3 tools/package.py --profile release --accessibility --signing-config /actual/private/signing.json
```

原生输入需要 zenity 或 kdialog，两者都没有会报错。tools/build.sh 自动设置项目 PKG_CONFIG_PATH；x86_64 Linux 还使用 tools/rustc-workspace.sh 包装编译器。仅复制最终 cargo 调用不等价。无图形会话的 CI 通过不代表原生对话框已实操验证。

SDL 使用锁文件中指定的源码版本；发行版没有预装 CMake/Ninja 时还需安装 `cmake ninja-build`。macOS 可通过 `brew install cmake ninja` 安装。

## macOS：macos_platform

需要原生 Apple Silicon 环境、Xcode Command Line Tools、Python 3.11+、Rust、Homebrew。xcode-select 仅未安装时执行：

```bash
xcode-select --install
brew install ffmpeg-full sevenzip openssl@3
export PATH="$(brew --prefix ffmpeg-full)/bin:$(brew --prefix openssl@3)/bin:$PATH"
cargo build --locked --release --features accessibility
python3 tools/package.py --profile release --accessibility --signing-config /actual/private/signing.json
```

普通版的 cargo 与打包命令都去掉无障碍参数。应用自签、CMS 完整性签名、Apple Developer 签名和公证是不同检查。个人素材/helper 打包选项不用于公开发行。

### Python 打包测试的宿主要求

`tools/test_macos_bundle.py` 应在 Linux 或原生 macOS 上从仓库根目录运行：

```bash
python3 -B -m unittest discover -s tools -p test_macos_bundle.py -v
```

需要 Python 3.11+、`unzip` 和支持 Unix 权限、符号链接、硬链接、`fcntl.flock` 的本地文件系统；Ubuntu/Debian 安装 `python3 unzip` 即可运行合成夹具，不要求 FFmpeg、Rust 构建产物或原版游戏。Windows Python 直接运行这组测试会因执行位和 `fcntl` 缺失失败，不能将这种失败计为通过，也不要修改生产权限检查来适应错误宿主。使用 Linux CI、原生 macOS 或隔离的 Linux 容器/WSL Linux 文件系统；临时输出保留在 Linux 文件系统。

Linux 只执行合成打包事务，原生 Apple Silicon 签名往返测试会明确标为跳过。该项须另在 macOS 和 Xcode Command Line Tools 环境执行，Linux 成功不能代替原生结果。不要把所有 `tools/test_*.py` 都视为任意宿主可运行；按对应平台工作流选择测试组，并分别记录宿主、通过、失败和原生检查未完成的项目。详见 [macOS 构建指南](../packaging/macos/README.md#应用包结构检查)。

## iOS：ios_platform

需要完整 Xcode 和 iPhoneOS SDK（仅 Command Line Tools 不够）、Python 3.11+、Rust、Node.js/npm、Bash、GNU make、curl、xz、sevenzip、openssl。独立工作流的媒体工具配置如下：

```bash
rustup target add aarch64-apple-ios
brew install sevenzip openssl@3
mkdir -p .build-deps/ios-media-tools/bin
cd .build-deps/ios-media-tools
npm install --no-save --no-audit --no-fund ffmpeg-static@5.3.0 ffprobe-static@3.1.0
ln -sf "$(node -p "require('ffmpeg-static')")" bin/ffmpeg
ln -sf "$(node -p "require('ffprobe-static').path")" bin/ffprobe
export PATH="$PWD/bin:$(brew --prefix openssl@3)/bin:$PATH"
cd ../..
python3 packaging/ios/build.py --accessibility
```

普通版省略 --accessibility。保留同次构建的 IPA、standard.pak 和哈希，使用侧载工具重签 IPA。开发目录不要使用 --prune-sources：该 CI 节省空间选项会截断已打包的素材，不是构建前提。

## Switch：switch_platform

使用该分支 .github/workflows/switch.yml 与 switch/scripts/ci-container.sh 的 devkitPro/devkita64 流程，需要 Docker、devkitA64/libnx、Switch Rust 工具链及补丁、Bash、Python、FFmpeg，NSP kit 还需 hacBrewPack。镜像和 .ci-cache 不随 clone 安装，不能以桌面 stable Rust 的 cargo build 代替。可使用原生工作流直接上传产物，不必下载到本机。Switch TTS 无声是已接受例外，其他功能仍须验证。

## 环境变量与本机附加条件

| 名称 | 用途和条件 |
| --- | --- |
| PATH | 必须让当前构建进程找到以上工具；IDE、PowerShell、MSYS2、WSL 环境独立。 |
| JAVA_HOME、ANDROID_HOME / ANDROID_SDK_ROOT、ANDROID_NDK_HOME | Android 安装位置，按上文替换成实际路径。 |
| CLANNAD_PREBUILT_AUDIO_HELPER | Android 可选目录，必须同时含 libclannad_op_audio.so、COPYING.LGPLv2.1、ffmpeg-8.1.4.tar.xz。不设置则源码构建；不能只复制一个 .so 或复用桌面二进制。 |
| CLANNAD_TV_ENDING_CACHE | 可选，覆盖默认 .build-deps/tv-ending；目录须可读写，不是原版目录。不设置自动生成，不能假定别人有本机旧缓存。 |
| CARGO_TARGET_DIR | 可选，但部分打包脚本固定读取 target/，按本文打包时不要设置。 |
| CARGO_BUILD_JOBS、CARGO_INCREMENTAL | 可选内存/磁盘控制，例如 1 和 0，不修复源码或链接错误。 |
| CARGO_PROFILE_DEV_DEBUG、CARGO_PROFILE_TEST_DEBUG | 可选，0 减少调试信息，不等价于 release 优化。 |
| CLANNAD_BUILD_JOBS | helper 的 make 并行数，独立于 Cargo。 |
| OSSLSIGNCODE | Windows 可选的签名工具完整路径；不设置则查 PATH。openssl 也须可执行。 |
| CLANNAD_TIMESTAMP_URL | 可选 Windows 签名时间戳服务，需要网络。 |
| CLANNAD_ORIGINAL_GAME_DIR、CLANNAD_TEST_ORIGINAL、CLANNAD_ORIGINAL | 原版素材实测目录；tools/test_current_game.py --original 会为测试进程设置三者，不能假定其他电脑已有该环境。只用玩家授权的本地素材。 |
| CLANNAD_NWA_REFERENCE_DECODER | 全量素材检查的独立 NWA 参考解码器，用于比较解码输出。通过测试脚本 --nwa-reference-decoder 显式指定，不能把本机二进制默认视作仓库依赖。 |
| CLANNAD_LEGACY_SAVES | 当前原版存档目录，须有 global.sav 和至少一个编号 .sav；通过 --legacy-saves 指定。可与安装目录分开，不再要求私人 .legacy-ref 布局。 |
| CLANNAD_LEGACY_INSTALL、CLANNAD_TRANSFER_INSTALL | 上述存档匹配的原版安装目录；测试入口会设置为 --original，用于现有导入/导出的兼容性检查。 |
| CLANNAD_TRANSFER_PROFILE | 当前 remake 的故事存档子目录，须有可导出的有效存档；通过 --transfer-profile 指定。测试只在独立临时目录写入导出包。 |
| CLANNAD_LEGACY_STEAM_STATS | 可选，原版 Steam 统计文件。显式设置后必须存在；未提供时检查成就不伪造时间。 |
| CLANNAD_RELEASE_P12_BASE64、CLANNAD_RELEASE_PASSWORD | CI Secrets，不是开发二进制的编译前提，不能提交源码。 |
| HTTP_PROXY、HTTPS_PROXY | 网络需要时设置；Git/Cargo/SDK Manager/npm/Homebrew 可能各有独立代理配置。 |

signing.json 包含 keystore、password_file、alias，相对路径按配置文件目录解析。公开证书不含私钥；没有仓库发行私钥的开发者使用开发构建或自己的签名身份，不能静默替换仓库证书。

国内镜像只用于加速，需记录实际 Cargo source replacement 和代理；不提交含个人路径、账号、令牌的全局配置。报错应附分支提交、OS/架构、工具版本、完整命令和可选变量，隐藏密码令牌。镜像返回 504 等下载错误时，可切回官方源重试；不要为绕过下载错误修改依赖版本或锁文件中的校验值。

本轮 Windows 主机使用 Rust 1.97.1、Python 3.14.7、Node.js 26.15.1；早期 Android Java 检查使用 JDK 23，随后本机 SDK/D8 特殊路径检查使用 PATH 中的 JDK 25.0.5.1，CI 仍使用 JDK 17。它们是分项实测记录，不是新增最低版本，也不代表三个 JDK 均完成了整包构建。本机 Cargo 全局配置将 crates.io 替换为 `sparse+https://rsproxy.cn/index/`，其他开发者可使用官方源；windows_platform 分支的 `.cargo/config.toml` 会配置 Windows `+crt-static`，其他分支应以其实际配置为准，main 没有该文件。GitHub 连接需要加速时，本机使用系统代理 `127.0.0.1:2080`，此地址只属于本机，不是其他电脑的构建前提。

本轮 SDL 的构建实际由 CMake crate 自动找到 Visual Studio 2022 Community 自带的 CMake/MSBuild，而非依赖 PATH 中的 `cmake`。本机另有 Python 安装的 CMake 3.31.6/Ninja 1.13.2，可按上文方法显式启用。没有安装 Visual Studio 对应组件的主机不能假定这种自动探测也会成功。

需要当前原版素材的全量实测使用以下入口，并将示例路径替换成自己拥有且授权的目录/程序。此脚本包含被标注 ignored 的素材检查，普通 cargo test 不等价：

```text
python tools/test_current_game.py --original /actual/game --nwa-reference-decoder /actual/decoder --tv-ending-cache /actual/writable/cache --legacy-saves /actual/original/saves --transfer-profile /actual/remake/story-saves
```

入口覆盖整个 Cargo workspace 的库、程序和已注册集成目标，包含需要真实数据的 ignored 检查。完整运行缺少存档输入会在启动 Cargo 前失败。单独使用 cargo test 时，真实存档检查会明确列为 ignored；用 --include-ignored 运行它们时缺少输入会失败，不再直接返回成功。各项数量依据当前输入和当前上游表核对，不假定开发者私人目录中的旧 41 槽存档。

尚未准备原版素材、参考解码器或有效存档时，可用 --filter 运行不依赖缺失数据的专项，但必须记录完整实测未完成，不能删除测试或将其计为已通过。真实存档检查只读取源目录，导入、导出和冲突检查写入测试自己的临时目录；仍建议先保留玩家存档备份。

构建文档验证、主机测试、原生编译、系统对话框实操、读屏听感、震动和全流程玩家验收分别记录，不能互相替代。普通/无障碍版须保持应用标识、版本、程序名、内部目录、存档和签名身份相同，仅附件名区分。新代码未重建和验收前，旧包不能证明通过。

Windows 原生输入实测入口为 `python tools/check_native_input_windows.py`。它会运行 5 项真实 WinForms 检查，并以当前 Cargo.lock 的 windows-sys 版本临时编译同一生产生命周期模块；因此除了 Python/PowerShell 还需要 Rust/Cargo、MSVC 链接器，首次可能需要联网获取这两个小依赖。临时 target 目录由工具明确指定，不受个人 CARGO_TARGET_DIR 影响，测试后清理；不构建或复制游戏素材，也不代表读屏听感已验收。
