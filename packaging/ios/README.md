# iPad 构建

在 `ios_platform` 分支的仓库根目录运行命令。需要 Apple Silicon Mac、完整 Xcode 及其 iPhoneOS SDK、Rust 1.94 或更新的 stable 工具链、Node.js 18+、Python 3.11+、Homebrew。只有 Xcode Command Line Tools 的环境没有 iPhoneOS SDK，不能链接 iPad 应用。

先确认 Xcode 路径、开发者许可和首次启动组件已就绪，再检查：

```bash
uname -m
xcode-select -p
xcodebuild -version
xcrun --sdk iphoneos --show-sdk-path
rustc --version
node --version
python3 --version
rustup target add aarch64-apple-ios
```

`uname -m` 应为 `arm64`。如果电脑有多份 Xcode，可在当前终端设置 `DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer`，路径改成实际安装位置；后续命令需要在同一终端执行。

构建时需要主机上的 `ffmpeg`、`ffprobe`，且必须能以 `libvorbis` 编码并解码 Vorbis。仓库提供与原生 CI 共用的检查脚本：

```bash
bash .github/ci/macos-ffmpeg.sh
```

如果脚本安装了 Homebrew 的 `ffmpeg-full`，本地后续命令还需在当前终端设置 PATH；脚本会输出对应命令。也可显式执行：

```bash
export PATH="$(brew --prefix ffmpeg-full)/bin:$PATH"
```

iOS 原生播放库由 `packaging/ios/build-audio.sh` 自动下载并校验固定版本 FFmpeg 源码，用 Xcode 编译到 `target/ios-audio/`。这与上述主机媒体处理工具用途不同；系统还需提供 Xcode 的 `clang`、`make` 和系统自带的 `bash`、`curl`、`tar`、`shasum`、`sips`。不需要 pip 第三方包、发布者私钥或 Apple Developer 证书来生成未签名 IPA。

构建脚本按仓库下的 `target/` 查找 Rust 库与资源计划。当前不要设置 `CARGO_TARGET_DIR`，也不要在个人 Cargo 配置中覆盖 `build.target-dir`。下面的资源限制与 CI 一致：

```bash
unset CARGO_TARGET_DIR
export CARGO_BUILD_JOBS=2
export CARGO_INCREMENTAL=0
export CARGO_NET_OFFLINE=false
python3 -m unittest discover -s packaging/ios -p test_native_build.py -v
python3 packaging/ios/build.py
python3 packaging/ios/build.py --accessibility --skip-pack
```

`CARGO_BUILD_JOBS` 可按本机内存调整；`CARGO_NET_OFFLINE=false` 允许首次下载 Rust 依赖。脚本默认使用 Cargo 的 `ios` profile，继承 release 优化并关闭跨库 LTO。`--skip-pack` 仅复用同一份代码构建计划匹配的 `dist/standard.pak`；哈希不一致会失败，应重新生成资源包。

输出为 `dist/clannad-remake-v<版本>-ios-arm64-unsigned.ipa`、`dist/clannad-remake-v<版本>-ios-arm64-accessibility-unsigned.ipa` 以及匹配的 `standard.pak` 和校验文件。两版均为 `Payload/CLANNAD.app/`，应用标识、程序名和文稿位置一致，安装后相互替换；由侧载工具重签 IPA。`standard.pak` 不在 IPA 内，需放入游戏的文稿目录。

仅验证代码和 UIKit 宿主链接可用 `python3 packaging/ios/build.py --accessibility --no-pack`；这仍编译原生播放库和实际应用，不包含媒体包，不能作为可游玩的完整发行版。上述 Python 测试只验证构建编排，不能代替原生编译、真机的 VoiceOver/TTS、触摸、安全区、原生对话框、音效及震动测试。

可选模拟器需额外安装 `aarch64-apple-ios-sim` Rust target 并传入 `--simulator`。GitHub 发行附件的发布者完整性签名与 Apple 安装签名不同；发布工作流还需仓库配置的 `CLANNAD_RELEASE_P12_BASE64`、`CLANNAD_RELEASE_PASSWORD`，以及 OpenSSL 3 和 7-Zip。私钥和密码不应放进仓库文件。
