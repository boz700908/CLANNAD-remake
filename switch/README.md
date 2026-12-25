# CLANNAD Remake · Nintendo Switch 移植（Atmosphère 自制软件）

本分支为装有 Atmosphère 的 Nintendo Switch 提供 NRO 和 NSP。精简 NSP 与 NRO 共用 SD 卡上的 `data/`（重制版数据）和 `original/`（玩家准备的原版资源）。完整 NSP 内含重制版数据，也需要 SD 卡上的 `original/`。

> **状态：能在 GitHub Actions 中编译、打包；尚未在真机上验证。** 下面标“未验证”的部分都还没有在 Switch 上跑过。

桌面版不受影响：Switch 代码都在 `cfg(target_os = "horizon")` 之后（手柄映射 `src/gamepad.rs` 是纯 Rust，桌面上只用于单元测试）。

## 状态

| 项目 | 状态 |
|---|---|
| 编译（GitHub Actions） | `.github/workflows/switch.yml`，devkitA64 容器；普通版产物 `nsp-kit-standard`、`clannad-remake-switch-nro-standard`；无障碍版产物 `nsp-kit-accessibility`、`clannad-remake-switch-nro-accessibility` |
| 渲染 | wgpu GLES + devkitPro switch-mesa（EGL），1280×720；底座模式可选 1920×1080（下次启动生效）。**未验证** |
| 资源 | 先找 RomFS（`romfs:/`，仅完整 NSP），再找 SD 卡 `sdmc:/switch/clannad-remake/data/`（精简 NSP、`.nro`）；启动时检查数据版本，见“数据文件夹与版本检查” |
| 音频 | rodio 混音 → libnx audout；按 HOME / 休眠时暂停供音线程。**未验证** |
| 手柄 | 可重新绑定，见下表与“按键设置”。**未验证** |
| 触屏 | 普通版点按执行鼠标操作；无障碍版使用游戏自管焦点与手势。**未验证** |
| 无障碍 | `accessibility` feature 启用共享焦点、键盘/手柄/触屏导航和反馈；Switch TTS 当前不出声，是已知限制。未完成真机验收 |
| 触摸输入边界 | libnx 的每个手指分别进入共享触点/手势模型；普通版仅首指拥有单击与拖动，无障碍版不再同时执行模拟鼠标动作。自动回归覆盖事件顺序与取消，仍需真机测试 |
| 存档 | 安装为 NSP 时使用主机存档（随用户账号）；`.nro` 用 SD 卡。**未验证** |
| 已知限制 | 真结局片尾（TV ending）画面边播边从 SD 卡解码（未经真机验证）；语音/音乐读入后常驻内存；按键提示图标目前只出现在按键设置界面，游戏内其他界面仍是键盘文字 |

## 按键

默认（“标准”预设、任天堂布局）：

| 操作 | 按键 | 方式 |
|---|---|---|
| 推进对话 / 确认 | A | 按下 |
| 返回 / 取消（阅读时打开菜单） | B | 按下 |
| 菜单 | + | 按下 |
| 按住快进 | R 或 ZR | 按住 |
| 自动模式开关 | Y | 按下 |
| 对话记录（再按关闭） | L | 按下 |
| 回退一句 | ZL | 按下 |
| 隐藏对话框 | X | 按下 |
| 快速存档 | −（短按） | 松开时触发 |
| 打开按键设置 | −（长按约 0.8 秒） | 长按 |
| 上下左右 / 选择选项 | 十字键或左摇杆（带死区，按住连发） | 连发 |
| 滚动对话记录、菜单列表 | 右摇杆 | 连续 |
| **紧急恢复默认按键** | **+ 和 − 同时按住 3 秒** | 固定，不能改 |
| 点击 | 触屏 | |

其他预设：

- **左手**：肩键左右互换（R 对话记录、ZR 回退、L/ZL 快进）。
- **单 Joy-Con（横握）**：一只 Joy-Con 横着拿时，四个按键按位置重新排列（右侧那颗是 A），SL = L（对话记录）、SR = R（快进），摇杆按下 = 菜单。选这个预设后，单只 Joy-Con 会被当作独立手柄。

“确认键位置”可切换为 **Xbox 布局**：A 与 B 在所有绑定中互换（下方的 B 确认、右侧的 A 返回）。

阅读时（故事画面）十字键左右不做事（避免误回退）；在菜单里左右用于翻页和调整。

## 按键设置（长按 −）

长按 − 打开按键设置。界面里的按键固定为：十字键 / 左摇杆上下选择，**A** 修改，左右调整选项，**X** 清除绑定，**B** 或 **+** 关闭并保存。

- 选中一个动作按 A，然后在 5 秒内按下想用的按键。
- 如果这个键已被其他动作使用，会提示冲突：**A** 替换（从原动作上移除该键），**B** 取消。
- “确认”和“返回”必须始终有按键，不能被清除或抢走。
- 同一个键可以同时承担“短按”和“长按”两个动作（默认的 −），不算冲突。
- 选项：预设、确认键位置（任天堂/Xbox）、摇杆死区、选项出现时震动（HD 振动）、主机模式 1080p。
- 设置保存在存档目录的 `controller.json`，旧版本自动备份为 `controller.json.bak`；文件损坏时先用备份，再不行就恢复默认，并给出提示。
- 绑定乱了怎么办：**同时按住 + 和 − 3 秒**，恢复默认并保存。

`controller.json` 示例（按键名：`A B X Y L R ZL ZR Plus Minus DUp DDown DLeft DRight LStick RStick SL SR NavUp NavDown NavLeft NavRight`，`Nav*` 是左摇杆方向）：

```json
{
  "format": "clannad-remake/controller",
  "version": 1,
  "preset": "default",
  "layout": "nintendo",
  "bindings": { "confirm": ["A"], "back": ["B"], "fast_forward": ["R", "ZR"], "...": [] },
  "deadzone": 0.2,
  "repeat_delay_ms": 400,
  "repeat_interval_ms": 110,
  "scroll_speed": 12.0,
  "rumble": true,
  "docked_1080p": false
}
```

按键图标使用主机自带的 NintendoExt 共享字体（`plGetSharedFontByType`），所以显示的是系统里的按钮符号。

## 存档与账号

- **安装为 NSP 时**：启动时系统会要求选择用户（NACP 设为“需要账号”）。存档写进该用户的**主机存档数据**（标题 ID `01004C414E4E0000`），因此：
  - 在“系统设置 → 数据管理 → 管理存档数据”里能看到、删除；
  - 可以用 [JKSV](https://github.com/J-D-K/JKSV) 或 [Checkpoint](https://github.com/BernardoGiordano/Checkpoint) 备份/还原；
  - 每次写入（存档、设置、CG/音乐/成就记录、按键设置）后立即提交（commit），另外每 20 秒、按 HOME/休眠、退出时也会提交。空间不足时自动扩容（起始 64 MiB，上限 1 GiB）。
  - 第一次以 NSP 启动、主机存档为空时，会自动导入 `.nro` 在 SD 卡上的旧存档。
  - 主机存档打不开时（极少见），本次改用 SD 卡存档并提示。
- **`.nro`**：存档在 `sdmc:/switch/clannad-remake/saves/`。
- 崩溃信息始终写在 SD 卡 `sdmc:/switch/clannad-remake/fatal.txt` 和 `stderr.txt`。

## 离线检查更新

在电脑上下载[版本清单](https://raw.githubusercontent.com/MuRongxin/CLANNAD-remake/updates/updates.json)，放到 SD 卡的 `/switch/clannad-remake/updates.json`。打开「环境设置 → 系统 → 检查更新」即可读取，也可以在这里关闭启动时检查。刷新清单时需手动替换该文件。

Switch 不联网检查。程序只比较清单中明确列出的 Switch 版本和有版本日期的已安装高清包。清单未列出 Switch 时，游戏版本显示为独立发布。缺少清单不影响游戏启动。

## 制作 NSP（推荐：用 CI 的 nsp-kit）

CI 不接触任何主机密钥，也不上传原作资源。它产出一个 **`nsp-kit`**：已编译的程序（`exefs/main`、`main.npdm`）、`control/`（NACP 和各语言图标）、生成 data 文件夹所需的清单与脚本（`romfs-src/`）、`make-nsp.sh`、`make-data.sh`，以及从源码编译的 `hacbrewpack`（Linux x86-64 静态程序）。最终 NSP 在**你自己的电脑上**用**你自己的密钥**生成。

1. 用 [Lockpick_RCM](https://github.com/shchmue/Lockpick_RCM) 从**你自己的主机**导出 `prod.keys`（通常在 SD 卡 `switch/prod.keys`）。
2. 打开仓库的 Actions → “Nintendo Switch homebrew” 最新成功的运行，下载普通版 **`nsp-kit-standard`** 或无障碍版 **`nsp-kit-accessibility`** 并解压。
3. 在 Linux 或 Windows 的 WSL 中：

```bash
cd nsp-kit
chmod +x make-nsp.sh make-data.sh hacbrewpack
./make-nsp.sh /path/to/prod.keys          # → nsp-kit/CLANNAD.nsp（精简，只含程序）
```

精简模式不下载素材、不需要 git，几秒钟完成（hacbrewpack 的 `--noromfs`：程序 NCA 不带 RomFS 段）。

### 准备 SD 卡

在电脑上解开与程序同一次构建的 `nsp-kit`，安装 Git、Python 3 和 FFmpeg，在工具包目录执行：

```bash
bash make-data.sh
python3 prepare-original.py "/你的/CLANNAD原版游戏目录" original
```

将两个文件夹复制到 SD 卡的 `switch/clannad-remake/`。`data/` 存放重制版剧情、美术与独立 TV 动画。`original/` 存放工具从玩家原版安装中找到的配乐、语音、音效、片头音轨与美术。FFmpeg 只在电脑上提取一次片头音轨。启动时会核验原版资源。

已有本次提交的源码时，可用 `bash make-data.sh --assets /path/to/checkout` 从本地准备重制版数据。`--update DIR` 只修复同一次构建中已有、版本和索引校验均匹配的数据目录。缺失版本记录、换版本或校验失败时，运行 `bash make-data.sh` 重新生成。

### 完整 NSP（旧方式）

```bash
./make-nsp.sh --full /path/to/prod.keys   # → nsp-kit/CLANNAD-full.nsp（原版资源仍从 SD 卡读取）
./make-nsp.sh --full /path/to/prod.keys /path/to/CLANNAD-remake-Switch   # 用现成仓库的素材
```

- NSP 装上后报“无法启动软件”：见下面的“NSP 无法启动”。
- 想用自己编译的 hacbrewpack：`HACBREWPACK=/path/to/hacbrewpack ./make-nsp.sh ...`
- macOS 请自行编译 [hacBrewPack](https://github.com/rlaphoenix/hacBrewPack) 后用 `HACBREWPACK=` 指定。

**`prod.keys` 绝不能提交到仓库或分享给任何人。** 它只在你本地被 hacbrewpack 读取。

## 安装 NSP 与更新

1. 在 Switch 上打开 [DBI](https://github.com/rashevskyv/dbi)（或 Tinfoil、Awoo Installer 等同类安装器）。
2. 安装 `CLANNAD.nsp`（精简版很小，USB 或直接放 SD 卡安装都可以；也可通过 USB 安装）。
3. 确认 SD 卡上有 `sdmc:/switch/clannad-remake/data/`（完整 NSP 已内置此目录），并确认 `original/` 就位，然后从 HOME 菜单启动“CLANNAD 重制版”。
4. **更新**：下载新的 `nsp-kit`，运行 `./make-nsp.sh /path/to/prod.keys`，用 DBI 覆盖安装新的 `CLANNAD.nsp`。data 文件夹不用动，主机存档保留。只有当启动时提示数据版本不匹配（或更新说明要求）时，才需要用新 kit 重新运行 `make-data.sh`。
5. 精简版与完整版标题 ID 相同（`01004C414E4E0000`），可以互相覆盖安装；精简版覆盖完整版后，旧的 RomFS 随之删除，改读 SD 卡。两者都在时优先使用 RomFS。

## NSP 无法启动（“无法启动软件。请在HOME菜单中再试一次”，没有错误代码）

`.nro` 能运行、NSP 却在 HOME 菜单报这句话，说明**程序本身没问题**，问题在“主机是否接受这个 NSP”。按可能性排序：

1. **（最可能）Atmosphère 的 loader（ldr）没有打 ACID 签名补丁。** 自制 NSP 的 `main.npdm` 是自己生成的，里面的 ACID **没有任天堂签名**（hacBrewPack 只把 ACID 里的公钥换成它自己的，用来签 NCA 头的第二个签名）。系统 10.0.0 起，Atmosphère 的 loader 启动已安装软件时会校验 ACID 签名（`stratosphere/loader/source/ldr_meta.cpp` 的 `ValidateAcidSignature`），没打补丁就拒绝启动，HOME 菜单只显示这句话，通常没有错误代码。
   - 改过的商业游戏 NSP（例如保留**原版已签名 npdm**、只重建 NCA/CNMT 哈希的那种）只用到 **fs/es** 补丁，所以“它们能玩”并不说明 ldr 补丁在。
   - `.nro` 用标题接管启动时，Atmosphère 按 hbl 方式加载，**不校验 ACID 签名**，所以 `.nro` 正常。
   - Atmosphère 1.7.0 起 fusee **不再给 KIP 打 IPS 补丁**（`atmosphere/kip_patches/` 对 fusee 无效），而 ldr 补丁每个 Atmosphère 版本都会变。
2. **已确认：NACP 的录像 `VideoCapture = 2`（Enable）让 `am` 崩溃 2128-0007。** 实机拆分：只开选用户、选用户 + 存档都正常，选用户 + 录像必崩（FW 21.2.0 / AMS 1.12.1）。Enable 时 am 会通过 ns 提升系统内存并自己分配录像缓冲。自 89124ef 起默认 0（关闭录像，截图仍可用）；`--video-capture 2` 仅供复现。
3. npdm 的内容（变体 B 测试）。已修正一处：主线程可用核心原来写成 0–3，应用程序只能用 0–2（libnx/hacBrewPack 模板和 hbl 都是 2），现在与模板一致。
4. 没有 logo 段：V3 证明**不是**原因。现在仍默认带 logo（`--no-logo` 去掉）。
5. 标题 ID `01004C414E4E0000` 或旧安装残留。诊断 NSP 都用 `05…` 开头的独立标题 ID，如果它们都能启动、只有正式版不行，就是这一条：在“数据管理”里删除软件后重装。
   - 参考 [renpy2nsp](https://github.com/ec666/renpy2nsp)：它同样用 hacBrewPack 3.05 默认参数打包（keygeneration 1，ACID 不签名，**总是带 logo 段**），但**强制标题 ID 首字节 10–ff**（避开官方 `01`–`0f` 段），据称这样打出的 Ren'Py 游戏 NSP 都能正常启动。想按它的方式试：`./make-nsp.sh --logo --tid 114C414E4E000000 /path/to/prod.keys`（新标题，和旧的 CLANNAD 并存，存档不共享）。
6. 密钥世代 / SDK 版本：hacBrewPack 默认 keygeneration 1、SDK 12.17.0，任何固件都支持，几乎不可能。

### 先检查签名补丁（ldr 最重要）

- **sys-patch**（`atmosphere/contents/420000000000000B`）：开机后看 SD 卡 `sdmc:/config/sys-patch/log.ini`，`[ldr]` 下 `noacidsigchk=Patched (sys-patch)` 或 `Patched (file)` 才对；`Unpatched` 表示没打上，多半是 sys-patch 比 Atmosphère 旧，更新 sys-patch 后重启。装了 Tesla 覆盖层的话，`sys-patch` 覆盖层显示同样的状态（绿色 = sys-patch 打的，黄色 = 已被 sigpatches 打过）。`[fs]` 和 `[es]` 也应是 Patched。
- **hekate 启动（fss0）**：`bootloader/hekate_ipl.ini` 的启动项要有 `kip1patch=nosigchk`，而且 `bootloader/patches.ini` 必须有**当前 Atmosphère 版本**的 loader 条目。sigpatches 包比 Atmosphère 旧时，常见情况是 fs 补丁还在（改过的游戏能玩），ldr 补丁却缺失。
- **fusee 直接启动**：只有 `atmosphere/exefs_patches/`（es、nifm 等）生效，fs 和 ldr 只能靠 sys-patch。
- **版本**：Atmosphère 与固件版本在“系统设置 → 系统”里（形如 `20.x.x|AMS 1.x.x|E`）；诊断程序 T 也会显示。sys-patch 要支持这个 Atmosphère 版本。

### 诊断 NSP（一次装好，逐个测试）

```bash
./make-nsp.sh --diag /path/to/prod.keys                     # → nsp-kit/diag-nsp/*.nsp（每个几十 MB 以内）
./make-nsp.sh --diag /path/to/prod.keys --signed-npdm /path/to/main.npdm   # 另加 S（见下）
```

每个 NSP 标题 ID 不同，可以同时安装；HOME 菜单里名字后面带 `[T]` `[U]` `[A]` 等。

| 变体 | 标题 ID | 内容 | 测什么 |
|---|---|---|---|
| **T** | `05004C414E540000` | 最小 libnx 测试程序 + libnx 模板 npdm + 无存档 NACP + logo | **任何自制 NSP 能否启动**（环境 / ldr 补丁） |
| **U** | `05004C414E550000` | 测试程序 + **我们的** npdm + **我们的** NACP（存档、选用户） | 我们的元数据本身 |
| A | `05004C414E410000` | 游戏 + 生成的 logo | 缺 logo 段 |
| B | `05004C414E420000` | 游戏 + libnx 模板 npdm（主线程栈 1 MiB，与 hbl 下运行 `.nro` 时相同） | npdm |
| C | `05004C414E430000` | 游戏 + 无存档 NACP（不选用户、无存档、无录像；存档改写 SD 卡） | NACP |
| D | `05004C414E440000` | 游戏 + logo + libnx npdm + 无存档 NACP | 以上全部 |
| S（可选） | 那款游戏的 ID | 测试程序 + **任天堂签名**的 `main.npdm` | 专门区分 ACID 签名问题 |

**安装与测试顺序**：用 DBI 安装 → 先启动 **T** → 再 **U** → 再 **D** → 最后 A、B、C。游戏变体（A–D）也读 `sdmc:/switch/clannad-remake/data/`；没有数据时显示“数据缺失”画面——这也算**启动成功**。测试程序启动后显示固件、Atmosphère 版本等，按 + 退出，并写入 `sdmc:/switch/clannad-remake/nsp-canary-<标题ID>.txt`。

| 结果 | 含义 / 下一步 |
|---|---|
| **T 失败**（同样的“无法启动软件”） | 主机拒绝**所有**自制 NSP：几乎可以肯定是 ldr ACID 补丁。按上节检查 sys-patch / hekate，修好后重启再试 T。 |
| T 失败、**S 成功** | 确认就是 ACID 签名校验（S 的 npdm 有任天堂签名，绕过了这一检查）。 |
| T 和 S 都失败 | 环境问题但不只是 ACID：检查 fs（NCA 签名）补丁、安装器设置，查看日志。 |
| T 成功、U 失败 | 我们的 npdm 或 NACP 有问题：看 B（换 npdm）和 C（换 NACP）哪个能启动。 |
| T、U 成功，A–D 中有的成功 | 能启动的那个变体的改动就是修复方法，告诉我结果，我改成默认。 |
| T、U 成功，A–D 全失败 | 与游戏程序本身有关：看下面的日志。 |
| 全部成功，只有正式 `CLANNAD.nsp` 不行 | 标题 ID / 旧安装残留：删除软件后重装用新 kit 做的 `CLANNAD.nsp`。 |

**S 怎么做**：需要一个**你自己的**正版游戏程序 NCA 里的 `main.npdm`（ACID 带任天堂签名），例如用 hactool：`hactool -k prod.keys -t pfs0 --outdir nsp_out 游戏.nsp`，再对最大的程序 NCA 运行 `hactool -k prod.keys --exefsdir exefs_out 程序.nca`（有 rights ID 的游戏要加 `--titlekey=...`，或用 nxdumptool 在主机上直接导出 ExeFS）。S 使用**那款游戏的标题 ID**，安装 S 会**替换该游戏的程序**，请选一款没装或可以重装的游戏，测完删除 S 再重装原游戏。脚本会拒绝没有签名的 npdm。

**单独组合选项**（可叠加；需要 python3）：`--logo`（用 kit 里生成的 logo）、`--logo=目录`（目录里放 `NintendoLogo.png` 和 `StartupMovie.gif`，例如用 `hactool -k prod.keys --section2dir=logo 程序.nca` 从自己的游戏里取出的 logo 段——任天堂原版 logo 不能随 kit 分发，但系统并不要求它）、`--tid 05004C414E4E0000`（换标题 ID，同时改 npdm 的 ACI0 和 ACID 范围，以及 NACP）、`--npdm-template`、`--no-save`、`--canary`、`--out 文件名`。例：`./make-nsp.sh --logo --no-save /path/to/prod.keys`。

kit 里的 logo 是程序画的简单图形（`NintendoLogo.png` 160×40 RGBA PNG，`StartupMovie.gif` 256×80 动画 GIF），不是任天堂的文件。

### 日志在哪里

- `sdmc:/atmosphere/crash_reports/`：程序崩溃报告（程序已经启动过才会有）。
- `sdmc:/atmosphere/fatal_reports/`：系统级致命错误。
- `sdmc:/atmosphere/erpt_reports/`：系统错误报告，启动被拒时可能留下记录。
- `sdmc:/config/sys-patch/log.ini`：补丁状态。
- `sdmc:/switch/clannad-remake/fatal.txt`、`stderr.txt`：游戏自己的日志（游戏已启动才会有）；`nsp-canary-*.txt`：测试程序的输出。

测完在“系统设置 → 数据管理 → 管理软件”里删除诊断软件。

## 数据文件夹与版本检查

```
sdmc:/switch/clannad-remake/data/
├── standard.idx          资源索引（CLN1 格式，每个资源一行：bank、偏移、长度）
├── standard-0.bin …      资源 bank（每个 ≤ 512 MiB）
├── text/assets/…         启动时整块读取的文件：字体、开场美术、剧本/演出 JSON
└── ASSETS_VERSION        commit、资源数量、清单指纹（list=）、standard.idx 的 SHA-256
```

程序启动时（还没初始化图形之前）依次检查 RomFS 和 SD 卡：

- **找不到数据**、`standard.idx` 资源数量与程序不符、bank 缺失或被截断、`text/` 缺文件：这些都是**无法运行**的情况，屏幕上用系统中文字体显示原因（期望路径、找到的版本与需要的版本），**按 + 退出**；同样内容写入 `sdmc:/switch/clannad-remake/fatal.txt`。
- 资源清单缺失或与程序不匹配时，游戏会提示重新生成重制版数据。

## 风险提示

- 安装自制 NSP 属于修改主机内容。建议**只在 emuMMC（虚拟系统）中使用**，并用 [90DNS](https://gitlab.com/a/90dns) 或 Atmosphère 的 DNS MITM 屏蔽任天堂服务器，降低被封禁（ban）的风险。在联网的真实系统（sysMMC）上安装有被封的可能，后果自负。
- 本项目与任天堂、Key / Visual Arts 无关。

## 版权

- **不要分发包含 CLANNAD 原版资源的 NSP、RomFS 或 data 文件夹。** 它们只能用于你自己的主机。
- 移植代码改编自：
  - [MakrSas/horizon-switch](https://github.com/MakrSas/horizon-switch)（MIT，见 `switch/LICENSE.horizon-switch`）：自定义目标、`std/std.patch`、`nxshim`、构建脚本，以及 `patches/` 中 libc、getrandom、winit、wgpu 系列的补丁。
  - [nixentric/rpynx](https://github.com/nixentric/rpynx)（MIT）：手柄映射的设计（动作→按键位掩码、按下/按住/连发、预设、冲突检测、必需动作、+/− 紧急恢复、带备份的 controller.json）。
  - Otorhin 的 Renpy2Switch：主机存档的挂载、创建、提交与扩容流程。
  - 本仓库 `android_platform` 分支：资源 bank 格式与 glyphon 的 GLES 修复。
  - NSP 打包使用 [hacBrewPack](https://github.com/rlaphoenix/hacBrewPack)（GPL-2.0，CI 从源码编译，单独放在 kit 里，不链接进游戏）。

## 运行 `.nro`（调试用）

1. Actions 对应版本的 `clannad-remake-switch-nro-standard` 或 `clannad-remake-switch-nro-accessibility` 产物里有 `clannad-remake.nro`、`assets.txt` 与 `files.txt`。`.nro` 与精简 NSP 读同一个 `sdmc:/switch/clannad-remake/data/`，用同一次运行的 nsp-kit 的 `make-data.sh` 生成即可；或在完整仓库里运行 `switch/scripts/build.sh` 后 `switch/scripts/make-romfs.sh`，把 `switch/build/romfs/` 的**全部内容**复制过去。
2. 把 `.nro` 放到 `sdmc:/switch/`，**用“标题接管”方式启动**（按住 R 打开任意游戏进入 hbmenu），不要从相册启动（内存不够）。
3. 程序与 data 必须来自同一次构建。

## 本地构建（Linux）

需要 devkitPro（`devkitA64`、`libnx`、`switch-tools`、`switch-mesa`、`switch-libdrm_nouveau`）、Rust `nightly-2026-10-26`（带 `rust-src`）、Node.js 18+、Python 3.11+、FFmpeg、Git、curl、GNU make、主机 C 编译器与 libc 开发文件、tar、xz、coreutils、findutils，以及完整的 `assets/`。应从包含 `Cargo.toml` 的仓库根目录运行。仅下载 Rust 目标或只安装稳定版 Rust 不够，本分支会构建打过 Horizon 补丁的标准库。

以已安装 devkitPro 的 Debian/Ubuntu 主机为例，先安装主机依赖和固定 Rust 工具链：

```bash
sudo apt-get update
sudo apt-get install -y ca-certificates curl git make gcc libc6-dev python3 nodejs ffmpeg tar xz-utils coreutils findutils
rustup toolchain install nightly-2026-10-26 --profile minimal --component rust-src
# 通过 devkitPro 自己的包管理器补齐目标库；需要先按 devkitPro 官方说明安装该包管理器。
sudo dkp-pacman -S --needed devkitA64 libnx switch-tools switch-mesa switch-libdrm_nouveau
```

`switch/scripts/env.sh` 默认使用 `/opt/devkitpro`，并配置目标编译器、链接器搜索路径、固定 nightly 与修补标准库路径。安装在其他目录时，在运行前设置 `DEVKITPRO`。可选 `SWITCH_BUILD` 改变中间文件目录，`PROFILE` 默认为 `release`；改变 Rust nightly 需要同步维护 `switch/std/std.patch`，不能作为通用的构建绕过方式。首次准备会下载 Cargo.lock 中的精确 crate 并校验 checksum；需要访问 crates.io 和 Rust 工具链下载站点。 Horizon 补丁还覆盖 getrandom 0.3/0.4 与 zip 9.9 的平台边界。ZIP 条目流式读取/写入保持可用；该平台缺少整树安全解压需要的原子 no-follow 系统能力，所以 zip 的整树提取明确返回不支持，游戏自己的逐项图片导入事务不走该接口。

```bash
bash switch/scripts/build.sh                     # 普通版 → switch/build/clannad-remake.nro / .elf
bash switch/scripts/build.sh --features accessibility  # 无障碍版，输出路径与内部身份不变
switch/scripts/make-romfs.sh                     # → switch/build/romfs/（SD 卡 data 文件夹的内容）
switch/scripts/make-nsp.sh /path/to/prod.keys    # → switch/build/nsp-kit/CLANNAD.nsp（精简）
switch/scripts/make-nsp.sh --full /path/to/prod.keys   # → CLANNAD-full.nsp（用本仓库的素材）
switch/scripts/make-nsp.sh --diag /path/to/prod.keys   # → switch/build/nsp-kit/diag-nsp/（启动诊断）
```

两版只由 `accessibility` feature 和发行附件名区分。程序名、NRO 文件名、NSP 标题 ID、NACP 应用名称、数据目录和存档格式保持一致；连续本地构建会覆盖同一输出，需先将上一版产物另存。不要通过修改标题 ID、资源清单或存档 schema 来区分两版。

独立原生工作流对两版分别构建和验证。发行协调器从 `main` 的 “Build game release” 工作流启动，对六分支固定 SHA，再分别传入 `CLANNAD_ACCESSIBILITY=0` 或 `1` 调用容器入口；该值仅适用于 `switch/scripts/ci-container.sh`，不是游戏运行设置。容器入口以 root 安装依赖并把 Rust/Cargo 缓存置于仓库 `.ci-cache/`，不要在普通主机上直接运行。未设置该值时，容器入口兼容旧无障碍构建；其他非 0/1 值明确报错。

完整发行还需要 Linux 上的 Docker、GNU make、主机 C 编译器和 OpenSSL，以及仓库配置的发布者证书。固定提交的 hacBrewPack 会从其源码树编译随附的 mbedTLS，不要求另外安装系统 `libmbedtls-dev`。CMS 签名用于验证公开包的发布者和完整性，不等于 Nintendo 官方应用签名。签名私钥只来自本地 signing.json 或 Actions secrets，不进入工具包。原生编译和打包通过也不代表 Switch 真机的音频、触屏、震动及存档流程已经验收。

## 工作原理（简述）

- **目标平台**：`target_os = "horizon"`，`-Z build-std` 从打过补丁的 `rust-src` 构建 std，devkitA64 链接 libnx、switch-mesa 与 `nxshim`。
- **资源**（`src/asset_data.rs`）：每个资源一个槽位号，运行时从 `standard.idx` 查 bank 与偏移读取。字体、开场美术等启动时整块读取的文件用 `bundled_bytes!` / `bundled_text!` 标记：桌面版仍嵌入程序，Switch 版从 `text/` 读取（build.rs 扫描 `src/` 生成 `files.txt`），所以 NSP 里的程序很小。`build.rs` 还把槽位清单的 FNV-1a 指纹编进程序，与 `ASSETS_VERSION` 的 `list=` 比对。
- **启动检查画面**（`src/switch.rs` 的 `show_fatal_message`）：在 winit/EGL 之前用 libnx framebuffer + 系统共享字体（简体中文、标准）和 cosmic-text 绘制；没有共享字体时退回 libnx 文本控制台（英文）。
- **音频**（`src/audio/horizon.rs`）：rodio 混音，独立线程转 16 位 PCM 交给 audout；失去焦点时停止供音。
- **输入**（`src/gamepad.rs` → `src/switch_input.rs` → `src/ui/gamepad.rs`）：libnx 读取按键与摇杆，映射成游戏动作；菜单沿用键盘导航路径，阅读画面直接执行动作。
- **系统事件**（`switch/nxshim/nxshim.c`）：`SuspendHomeSleepNotify` + applet hook 报告焦点、休眠恢复、底座切换与退出请求。
- **存档**（`src/switch.rs`）：`envIsNso()` 时 `accountGetPreselectedUser` / `pselShowUserSelector` → `fsdevMountSaveData("save", …)`，失败则 `fsCreateSaveDataFileSystem` 后重试；写入后 `fsdevCommitDevice`，空间不足时 `fsExtendSaveDataFileSystem`。
- **NSP**：`switch/scripts/make_nacp.py`（NACP，`--minimal` 为无存档诊断版）、`npdmtool`（`switch/npdm.json`；诊断用 `switch/npdm-libnx.json`）、`switch/scripts/patch_npdm.py`（换标题 ID）、`switch/canary/canary.c`（诊断用最小程序）、`switch/scripts/make-nsp-kit.sh`（kit）、`switch/nsp-kit/make-nsp.sh`（精简 / `--full`）、`switch/nsp-kit/make-data.sh`（data 文件夹）、`switch/scripts/pack_assets.py`（打包、`--update`、`ASSETS_VERSION`）。NACP 与 npdm 不需要为 SD 卡改动：npdm 的文件系统权限是全开（`0xFFFFFFFFFFFFFFFF`），libnx 启动时自动挂载 `sdmc:`；没有 RomFS 时 `romfsInit` 失败被忽略。
