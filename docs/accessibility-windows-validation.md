# Windows 分支验证记录

状态：实现、自测中，用户尚未验收。

- 在原 `windows_platform` 分支接入语义焦点、共享朗读调度、剧情/历史、统一树、键盘和手柄操作，保留本平台的 `standard.pak` 映射、资源引导和高清素材入口。
- `cargo check --features accessibility` 已通过，日志 `target/windows-platform-accessibility-check.log`。首次检查包含依赖、SDL、资源包和片尾预处理，耗时约 22 分钟。
- CPyMO 同源 Tolk 运行库、许可和配置随构建携带。配置按原始字节保存。
- Windows 音频辅助程序由校验过的 FFmpeg 8.1.4 源码构建，构建配方及产物哈希通过；在 Windows 实际执行合成 WMA 到 48 kHz 双声道 PCM 的解码检查通过，未播放声音。
- Windows 原生 13 项共享状态机和 7 项 UI 测试通过，日志 `target/windows-platform-accessibility-tests.log`。UI 测试使用静默语音通道。
- 时间线模块 19 项回归全部通过，日志 `target/windows-platform-timeline-tests.log`，覆盖搜索、防剧透、收藏、恢复位置及原图导航。
- 素材策略检查通过；最终可执行文件及无障碍压缩包正在构建。

这些检查尚不代表真实读屏听感、完整剧情、手柄设备和用户验收通过。
