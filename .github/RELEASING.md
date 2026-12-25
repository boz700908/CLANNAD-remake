# 单独构建 iPad

在 [Build standalone Apple package](https://github.com/MuRongxin/CLANNAD-remake/actions/workflows/apple.yml) 点击 **Run workflow**，分支保留 `main`，选择 `ios-arm64` 后确认运行。

[本分支的工作流](workflows/ios.yml) 使用与工作流同一提交的源码和版本号。推送分支或标签不会自动打包。构建完成后，在运行记录的 **Artifacts** 下载未签名 IPA 和配套的 standard.pak 资源分卷，必须使用同一次构建的文件。构建产物和校验文件保留 7 天。

构建前检查外部原版资源策略。此流程不会创建公开发行版。Linux、Windows 和 Android 的发布方式见 [主分支发布说明](https://github.com/MuRongxin/CLANNAD-remake/blob/main/.github/RELEASING.md)。
