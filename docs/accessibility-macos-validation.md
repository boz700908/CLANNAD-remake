# macOS 无障碍验证记录

当前为实现和自测阶段，尚未完成用户验收。

- 在原 `macos_platform` 分支接入共享朗读调度、语义焦点、剧情与历史、统一时间线树、键盘和手柄导航。
- 保留 macOS 原有外部资源描述符、启动资源目录原生选择、ZIP 素材直读及音频加载流程。原生窗口使用系统辅助技术。
- macOS 朗读使用主线程上的 `NSSpeechSynthesizer`，共享层负责排队、原配音等待和取消。
- Linux 容器的 `cargo check --offline --features accessibility` 已通过，日志为 `target/macos-original-branch-check-2.log`。这验证共享代码类型，不代表 macOS 原生运行通过。
- 时间线导出一致性检查通过：6700 场景点、310 选项、7993 连接。影片暂存打包的两项 Python 测试通过。
- macOS 打包的 Python 夹具在 Linux 容器通过 29 项，跳过 1 项需要原生 macOS 的测试。直接在 Windows 执行这组夹具会因 Unix 权限语义而失败，不能用于判定 macOS 打包结果；已在容器补齐 ZIP 工具后复测。
- 最新 14 项共享/后端及 7 项 UI 测试已通过，日志 `target/macos-original-branch-tests-final.log`。覆盖候选目录翻页和三种输入联动。
- 时间线搜索/收藏 4 项及原导航集成 14 项全部通过，日志 `target/macos-timeline-explore-tests-final.log`、`target/macos-timeline-integration-tests.log`。此前暴露的防剧透默认值、已选标记和持久记录遗漏已修复并通过复测。
- Linux 停止进程挂起的独立回归通过，停止超时清空待播并报告不可用，退出不阻塞 UI。UI 逻辑测试使用静默语音通道，真实语音通道另行验证。
- `.github/workflows/accessibility-native.yml` 在 macOS runner 上测试、构建、检查 Mach-O 并打包无障碍应用；原生结果待补充。

待实际设备验证：中文和日文听感、原配音与 TTS 完成顺序、自动阅读、VoiceOver 下原生资源选择器、焦点返回和手柄震动。当前 Windows 主机不能代替这些验收。
