# 自动构建与发布

推送 `v主版本.次版本.修订号` 标签时，**Build game release** 自动构建以下四个平台的游戏包；iPad 可侧载包由 `ios_platform` 的独立工作流构建。日常 push 和 PR 继续运行现有检查。

| 游戏包 | 源码 | 构建环境 |
| --- | --- | --- |
| Linux x86_64 | 版本标签指向的提交 | Ubuntu 24.04 |
| Windows x64 | `windows_platform` | Ubuntu 24.04，MinGW 交叉编译 |
| Android ARM64 | `android_platform` | Ubuntu 24.04，JDK 17、Android SDK 35、NDK r27 |
| macOS Apple Silicon（实验性） | `macos_platform` | macOS 15 ARM64 |

构建开始时固定各平台提交，核对发布者，并将提交写进 Release 说明。Linux、Windows、Android 和 macOS 的 `Cargo.toml` 版本必须与标签一致。iPad 在独立工作流中使用 `ios_platform` 的版本。macOS 使用临时本地签名，未经 Apple 公证。

默认构建和公开发行包不得嵌入或携带原版游戏音频。构建前检查源分支的 `packaging/audio-policy.json` 和 Git 跟踪文件，打包前检查可执行文件的外部音频构建标记；Linux CI 还会验证缺少本地音频时必须要求原版目录。尚未迁移此约束的平台分支会被发布流程拦截，须在 Linux 用户验收、同步并验证各平台后再发布。已有旧发行包不会由这次修改自动替换。

## 首次配置签名

正式打包必须沿用现有 Murongxin 证书，证书指纹已固定。缺少密钥或指纹不符会在编译前失败，不会生成替代密钥。

使用拥有仓库 Secrets 写入权限的 GitHub CLI 登录，然后在保存着原有签名配置的机器上执行：

```bash
gh auth login
python3 .github/ci/configure_signing.py
```

脚本校验证书后，将现有密钥和密码加密写入仓库 Actions Secrets：

- `CLANNAD_RELEASE_P12_BASE64`
- `CLANNAD_RELEASE_PASSWORD`

私钥不会提交到 Git、写入命令参数或上传到 Release；构建机临时文件在任务结束时删除。无需额外提供发布 token，工作流使用该次运行的 `GITHUB_TOKEN`。

## 发布新版本

1. 完成并推送各平台分支的修改，按上面的要求核对版本号，例如 `2.2.0`。
2. 在包含这些版本信息的 `main` 提交上创建标签并推送：

   ```bash
   git tag v2.2.0
   git push origin v2.2.0
   ```

3. 工作流检查版本和签名，创建未公开的 Release 草稿。各平台并行构建，分卷、APK 和 IPA 以 `ci-pending-` 前缀暂存在同一草稿中。
4. 四个平台构建成功后，按 Linux、Windows、Android、macOS 的顺序逐个上传正式附件。Windows 和 Android 的无障碍版使用附件名中的 `-accessibility` 后缀，同时上传并校验。iPad IPA 和资源卷由 `ios_platform` 独立工作流发布。每卷校验通过后移除对应的暂存文件，最后写入两份校验清单。
5. 全部校验通过后才公开 Release。中途失败会保留草稿，重试时跳过已按顺序上传且校验一致的附件。已发布版本不会被覆盖。

Android 签名 APK 小于 **2 GiB** 时直接提供下载，达到上限时才按 **2000 MiB** 分卷。桌面游戏包按 **2000 MiB** 分卷。iPad 独立工作流提供未签名 IPA，配套的 `standard.pak` 按 **1800 MiB** 分卷。下载同平台全部分卷后用 7-Zip 打开 `.7z.001`。最终附带 `SHA256SUMS.txt` 和 `ORIGINAL-SHA256SUMS.txt`，不发布签名旁文件、证书或开发记录。包直接上传 Release 草稿，不另外长期保留整套 Actions artifacts。

## 手动验证与构建

在 Actions → **Build game release** → **Run workflow**，选择 `main`，填写已有版本标签：

- 勾选 **validate_only** 只检查源提交、版本和签名，不编译、不创建 Release。请使用与平台分支版本匹配的标签。
- **include_macos** 默认勾选。仅在手动运行时可以取消勾选，跳过 macOS。
- **test_build** 使用各平台分支的当前提交完整试跑，`tag` 填源码版本（例如 `v2.0.0`）。生成独立的 `build-test-v2.0.0-运行编号` 标签和草稿，保留游戏版本号。即使勾选 publish，也不会公开测试草稿。草稿的临时链接会随编辑变化，请按表格列出的文件名末尾从 Assets 下载。验证完成后可删除该草稿和专用测试标签，保留正式版本。
- **publish**：全部成功后公开；不勾选则保留草稿，供维护者先下载检查。

正式构建要求填写尚未发布的版本标签。重试草稿时，各平台固定提交必须与草稿记录相同；若分支已经变化，先检查并删除旧草稿，再重新发起。需要重试某一失败任务时，优先使用 Actions 的 **Re-run failed jobs**，沿用本次固定提交。
