# 自动构建与发布

推送 `v主版本.次版本.修订号` 标签时，**Build game release** 为 Linux、Windows、Android、macOS、iOS 和 Switch 各构建普通版与无障碍版。手动运行此流程及测试草稿也使用同一范围。日常 push 和 PR 继续运行现有检查。

| 游戏包 | 源码 | 构建环境 |
| --- | --- | --- |
| Linux x86_64 | 版本标签指向的提交 | Ubuntu 24.04 |
| Windows x64 | `windows_platform` | Ubuntu 24.04，MinGW 交叉编译 |
| Android ARM64 | `android_platform` | Ubuntu 24.04，JDK 17、Android SDK 35、NDK r27 |
| macOS ARM64 | `macos_platform` | 原生 Apple Silicon macOS 15 |
| iOS ARM64 | `ios_platform` | macOS 15，Xcode/iOS SDK |
| Switch ARM64 | `switch_platform` | Ubuntu 24.04，devkitPro 容器 |

构建开始时固定六个平台各自的提交，核对发布者，并将提交与两版标识写进 Release 说明。六者的 `Cargo.toml` 版本必须与标签一致；同平台两版必须使用相同 SHA。工作流显式设置 `RELEASE_PROTOCOL=dual-v1` 和矩阵的 `RELEASE_EDITION`，旧标签的过期启动器会在构建前失败，请从当前 main 手动执行重建。

默认构建和公开发行包不得嵌入或携带原版游戏音频。构建前检查源分支的 `packaging/audio-policy.json` 和 Git 跟踪文件，打包前检查可执行文件的外部音频构建标记；Linux CI 还会验证缺少本地音频时必须要求原版目录。尚未迁移此约束的平台分支会被发布流程拦截，须在 Linux 用户验收、同步并验证各平台后再发布。已有旧发行包不会由这次修改自动替换。

## 本复刻的交付条件

本轮 v2.2.1 整合尚未完成。以下平台拆分、更新清单与美术更新说明以最新上游为依据；不能把文档或旧包视作本轮验收通过。

普通版和无障碍版均须由工作流构建并直接上传，不能手动上传本地产物。两版应用身份、版本、程序名、签名、包内目录及存档位置相同，仅构建 feature 与发行附件名区分。本复刻协调器以十二个矩阵任务复用六平台原生构建入口，并直接上传同一个正式发行版。独立 Apple/Switch 工作流仍可用于专项验证，其临时 Artifacts 不等于正式 Release 附件。

清理草稿和正式发布之前，须完成六平台新源码的检查、原生构建及 Windows/Android 本地验证。不得继续沿用旧的 v2.2.0 标签、把任一协调器成功当成六平台通过，或将尚未实现的上传步骤当成可用功能。依赖、主机差异和附加变量见[构建环境](../docs/build-environments.md)，具体门槛见[发行说明](../docs/build-release.md)。

## 首次配置签名

正式打包沿用本复刻的发布者身份，仓库、证书别名和指纹由 [publisher.json](signing/publisher.json) 固定。原作者署名保留；缺少密钥或指纹不符会在编译前失败，不会生成替代密钥。各平台签名条件见 [signing/README.md](signing/README.md)。

使用拥有仓库 Secrets 写入权限的 GitHub CLI 登录，然后在保存着原有签名配置的机器上执行：

```bash
gh auth login
python3 .github/ci/configure_signing.py --repository boz700908/CLANNAD-remake --config /actual/private/signing.json
```

将示例配置路径替换为自己实际拥有的文件；Windows 使用对应的 `python` 命令。默认仓库、别名来自本复刻的公开签名策略，默认本地配置位置与 `tools/release_metadata.py` 共用。脚本校验证书后，将现有密钥和密码加密写入仓库 Actions Secrets：

- `CLANNAD_RELEASE_P12_BASE64`
- `CLANNAD_RELEASE_PASSWORD`

私钥不会提交到 Git、写入命令参数或上传到 Release；构建机临时文件在任务结束时删除。无需额外提供发布 token，工作流使用该次运行的 `GITHUB_TOKEN`。

## 发布新版本

1. 完成并推送各平台分支的修改，按上面的要求核对版本号，例如 `2.2.1`。
2. 在包含这些版本信息的 `main` 提交上创建标签并推送：

   ```bash
   git tag v2.2.1
   git push origin v2.2.1
   ```

3. 工作流检查版本和签名，创建未公开的 Release 草稿。各平台并行构建，分卷和 APK 以 `ci-pending-` 前缀暂存在同一草稿中。
4. 十二个构建任务成功后，按 Linux、Windows、Android、macOS、iOS、Switch 的顺序逐平台列出普通版和无障碍版。每个载荷及签名侧件校验后移除对应暂存文件；最后保留各版本原包清单，并写入全发行的 SHA256 清单。附件读取支持分页。
5. 全部校验通过后才公开 Release。中途失败会保留草稿，重试时跳过已按顺序上传且校验一致的附件。已发布版本不会被覆盖。

Android 签名 APK 小于 **2 GiB** 时直接提供下载，达到上限时才按 **2000 MiB** 分卷。桌面游戏包按 **2000 MiB** 分卷。下载同平台全部分卷后用 7-Zip 打开 `.7z.001`。最终附带 `SHA256SUMS.txt`、各平台/版本的 `ORIGINAL-SHA256SUMS-*.txt`、CMS 签名侧件与公开证书；私钥、密码、P12/PFX、临时配置和开发记录不会发布。包直接上传 Release 草稿，不另外长期保留整套 Actions artifacts。

## 单独构建 macOS 或 iPad

打开 [Build standalone Apple package](https://github.com/boz700908/CLANNAD-remake/actions/workflows/apple.yml)，点击 **Run workflow**，分支保持 `main`，选择一个平台后确认运行。

`main` 只提供手动入口。所选平台分支负责构建，工作流和源码使用同一提交。成功后在该次运行的 **Artifacts** 下载，文件保留 7 天。不会创建标签、Release 或更新通知。

- `macos-arm64` 使用 `macos_platform`，面向 Apple Silicon，采用临时签名，未经 Apple 公证。
- `ios-arm64` 使用 `ios_platform`，提供未签名 IPA 和同次构建的 `standard.pak` 资源分卷，每卷最多 **1800 MiB**。

## 版本清单

正式打包发布或手动更新 Release 后，**Publish update index** 校验附件与 SHA256 清单，按平台选取最新正式版，分别记录 `art-2x-YYYYMMDD` 和 `art-4x-YYYYMMDD`。独立分支 `updates` 只保存 [updates.json](https://raw.githubusercontent.com/MuRongxin/CLANNAD-remake/updates/updates.json)。草稿和预发布不会进入清单。校验失败时保留原文件，修正附件后可在 Actions 中从 `main` 手动重跑该工作流。

某个平台缺席时，更新清单继续指向该平台上一次有安装包的正式版。高清包和独立美术补丁的命名保持不变。

下载服务器通过 `python3 mirror_updates.py /path/to/share/updates.json --interval 600` 每十分钟同步一次，使用仓库中的 [同步脚本](ci/mirror_updates.py)，无需 GitHub 令牌。公开目录与上级临时目录应在同一文件系统上，以便校验成功后原子替换。省略 `--interval` 可单次同步。

## 独立美术更新（Linux、Windows、macOS、Android、iPad）

支持此功能的游戏版本可以在「环境设置 → 系统 → 检查更新 → 美术更新」中在线更新，也可通过「本地导入」多选 ZIP 或图片，同批不能混选。初次使用需要安装带此入口的游戏。仅替换重绘版立绘、剧情 CG 和背景，原版模式沿用玩家自己的资源。已安装的高清图按每张图的源文件哈希匹配，失配时优先显示新标准图。

点击「立即更新」后，游戏优先通过 [GH-Proxy](https://gh-proxy.com/docs/github-accelerator) 下载美术 ZIP，代理会收到玩家的 IP 和公开附件地址。下载或校验失败时自动改为直连 GitHub 重新下载。两条线路都失败时，可点「前往 GitHub」打开对应发布页，下载 ZIP 后通过「本地导入」安装。版本、文件大小和 SHA-256 只从 GitHub Raw 或 [GitHub Contents API](https://docs.github.com/en/rest/repos/contents#get-repository-content) 获取。

每份美术补丁对应一个游戏版本。发布前确认各目标平台的受影响源图与该版本一致，校验以打包前的 PNG 为准。游戏只读取适合自身版本的补丁，源图不匹配时整批拒绝安装。Switch 保留 SD 卡离线清单。

**少量修图可以直接分发图片。** 使用原资源编号作为文件名，如 `CGNG10.png` 或 `CGNG10.webp`，保留原尺寸和透明区域。请按文件原样发送，避免聊天软件改名或压缩。玩家可以一次选一张或多张静态图片，同批不能重复编号或混选 ZIP。整批校验通过后才生效。再次导入同编号图片会替换上次的版本。单图导入不改变美术包修订号。后续 ZIP 只在对应底图内容有变化时取代手动修正。

**在线更新使用增量 ZIP，每包只放本次要发布的图片。** 同一游戏版本内，修订号越大越新。第 1 包改 A、B，第 2 包只修 B，玩家最终使用第 1 包的 A 和第 2 包的 B。即使先装第 2 包再补第 1 包，B 也会保留第 2 包的修正。

1. 用 Python 3.11 或以上运行 `python3 tools/build_art_patch.py --base vX.Y.Z --revision 1`。每次都用玩家安装的完整发行版标签或对应提交作为 `--base`，用它校验源图、尺寸和立绘定位。新增、删除、改名及改变尺寸或定位的图片随程序发布。
2. 后续递增修订号。要按上次发布时的美术提交筛选本次改动，可用 `python3 tools/build_art_patch.py --base vX.Y.Z --revision 2 --since <上次美术提交>`。仅在上次发布的图片都已包含在该提交中时使用此方式。要单独发布指定图片，用 `--asset assets/art/章节目录/图片编号.png`，每张图写一次 `--asset`。两种方式都读取当前工作区的图片，允许再次修正同一张图或恢复到发行版的画面。
3. 检查 `dist/patch-vX.Y.Z-2/`，在隔离环境试导入。单包上限 512 MiB、1024 张，每张上限 64 MiB。用对应标签 `patch-vX.Y.Z-2` 创建正式 Release，上传 ZIP、`patch.json` 和 `SHA256SUMS.txt`，取消设为最新发行版。可在「更新内容」二级标题下列出变更。手动分发只需原样提供 ZIP。
4. 保留仍有独立修正的历史 Release。**Publish update index** 会核对清单与校验和。客户端按需补齐漏装的包，已全部被覆盖的包免下载。部分重叠时仍按 ZIP 下载，逐图选用最新修订。多包校验全部通过后统一生效，本地导入可多选 ZIP。
5. Linux、Windows、macOS、Android 和 iPad 的在线美术更新统一使用增量包（schema 2）。缺少独立的 `patch.json` 会导致索引校验失败。Switch 通过 SD 卡离线导入自定义图片。

## 手动验证与构建

在 Actions → **Build game release** → **Run workflow**，选择 `main`，填写已有版本标签：

- 勾选 **validate_only** 只检查源提交、版本和签名，不编译、不创建 Release。请使用与平台分支版本匹配的标签。
- **test_build** 使用各平台分支的当前提交完整试跑，`tag` 填源码版本（例如 `v2.2.1`）。生成独立的 `build-test-v2.2.1-运行编号` 标签和草稿，保留游戏版本号。即使勾选 publish，也不会公开测试草稿。草稿的临时链接会随编辑变化，请按表格列出的文件名末尾从 Assets 下载。验证完成后可删除该草稿和专用测试标签，保留正式版本。
- **publish**：全部成功后公开；不勾选则保留草稿，供维护者先下载检查。

正式构建要求填写尚未发布的版本标签。重试草稿时，各平台固定提交必须与草稿记录相同；若分支已经变化，先检查并删除旧草稿，再重新发起。需要重试某一失败任务时，优先使用 Actions 的 **Re-run failed jobs**，沿用本次固定提交。
