# 定时同步上游

`.github/workflows/upstream-sync.yml` 在默认分支 `main` 上每 6 小时检查一次（cron 使用 UTC），也可从 Actions 的 **Sync official upstream** 手动运行。勾选 `preview` 仅生成预演报告。

来源固定为官方 `MuRongxin/CLANNAD-remake`，目标为本复刻仓库。同步器自动发现全部上游分支，包括 `updates` 和以后新增的平台分支；保留 `updates.json` 中的官方仓库、下载位置和更新说明。游戏的更新检查继续优先复用官方服务，不另建一套素材更新清单。

- 新分支原样推送，能够快速前进的分支直接更新。
- 两边都有提交时，使用 Git 的正常三方合并，成功才推送，并保留两边历史。
- 有冲突的分支保持原样，在 Actions 摘要和 `upstream-sync-report` 附件中列出；其他能够同步的分支继续处理。
- 不强推、不自动选用某一边解决冲突、不删除复刻分支、不发布发行版。
- 同步后，如果该分支包含无障碍检查工作流，会明确调用 `workflow_dispatch`。使用 `GITHUB_TOKEN` 推送不会自动触发普通的 push 工作流，不能依赖它隐式触发测试。

无冲突合并仅说明 Git 能够合并源码，不代表新增界面已经适配无障碍或所有平台测试通过。仍需检查后续测试结果，并按全项目检查流程审查上游新增功能。定时任务不能代替玩家流程和朗读核对。

同步器使用 Git 2.38+ 的 `merge-tree --write-tree`，不切换工作区、不改动索引，也不执行拉取来的构建脚本。工作流需要本仓库的 `contents: write` 和 `actions: write` 权限，使用短期 `GITHUB_TOKEN`，无需新增个人令牌或发行签名秘密。仓库规则若阻止直接推送，运行会报告错误，不绕过规则。

本地预演需要 Git、Python 3.11+ 和已配置的 `origin`：

```text
python -m unittest discover -s tools -p test_sync_upstream.py
python tools/sync_upstream.py --report .build-deps/upstream-sync-report.json
```

只有显式传入 `--publish` 才推送。使用 `--dispatch-checks --repository boz700908/CLANNAD-remake` 还需要 GitHub CLI，并通过自己的凭据或 `GH_TOKEN` 登录。代理沿用本机 Git 的配置；工作流默认使用 GitHub 托管运行器的网络。
