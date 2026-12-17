# iOS 无障碍验证记录

状态：实现及平台适配中，共享类型检查通过；尚未通过原生完整构建或用户验收。

- 已接入共享语义焦点和朗读调度；正文、历史、统一树、设置及各鉴赏界面采用批准的输入行为。
- 保留 iOS 的安全区、资源映射、原生资源准备和音频恢复。时间线复用带安全区转换的移动端树导航。
- 语音使用 VoiceOver 公告或 `AVSpeechSynthesizer`；游戏触摸独占进入共享手势识别，后台及原生资源界面暂停游戏朗读。
- iOS 宿主接入 Core Haptics 和手柄触觉通道；不支持的硬件跳过触觉。
- 打包增加 `--accessibility`，保留独立 IPA、匹配的 `standard.pak` 及校验文件；原生 CI 正待提交后运行。
- Linux 共享代码检查通过，日志 `target/ios-platform-accessibility-check-2.log`。14 项共享/后端和 8 项 UI 测试通过，日志 `target/ios-platform-accessibility-tests.log`，包括跨 13 个次要界面的焦点浏览。
- 时间线模块的 24 项测试通过，日志 `target/ios-platform-timeline-tests-2.log`；包含宽屏/平板布局、边缘触摸探索、搜索坐标、收藏及恢复位置。无障碍版的边缘触摸测试按统一树的语义验证，普通版本保留原路线列表断言。
- 首轮检查暴露的 9 处旧接口差异已修复。
- 原生 SDK 链接、实际设备的朗读/触摸验收仍待完成。

不能用 Windows 或 macOS 测试结果替代 iOS 的实际验证。
