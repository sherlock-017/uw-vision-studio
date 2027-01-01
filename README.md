# UW Vision Studio

**水下机器人相机布局分析、补光设计与多路环视仿真** · v0.7.0 · Windows x64

在机身开孔前，先比较相机数量、安装位置和朝向。UW Vision Studio 将同一套布局的三维安装图、盲区分析和多路成像放在一个工作台上。选中一个盲点可以追查遮挡原因，调整机位后可以直接比较融合画面。

[快速开始](#快速开始) · [使用指南](docs/user-guide.md) · [开发与复验](docs/development.md) · [版本说明](docs/release-notes.md)

![安装工作台。左侧比较候选台数，中间查看机位和仿真画面，右侧复核覆盖与相机姿态](docs/guide/live-view.png)

## 快速开始

### 从源码运行

准备 Windows x64、支持 Vulkan 或 DirectX 12 的显卡及驱动、Rust stable 的 MSVC 工具链，以及 Visual Studio Build Tools 中的 C++ 桌面开发工具和 Windows SDK。首次构建需要下载 Cargo.lock 锁定的依赖。在 PowerShell 中执行以下命令。

```powershell
git clone https://github.com/sherlock-017/uw-vision-studio.git
cd uw-vision-studio
cargo run --release --locked
```

机身模型和[示例工程](assets/initial.uwv)已内嵌。运行三维仿真无需相机、FFmpeg 或独立服务器。

### 体验内置工程

1. 在 **工程中心 → 打开示例** 选择 ARV 2500 的全方向方案。依次点左侧的 8 台和 9 台，观察机位与近场盲区变化。
2. 按 **B** 显示盲点。打开 **对比方案 → 新增**，选一个样点，查看哪台相机能看到它，以及它在原图中的位置。
3. 点 **巡检预演**，展开仿真。切换鸟瞰、碗面或球面，查看拼接接缝。用 **同帧对比** 检查另一套机位在相同场景下的表现。
4. 点 **采用后编辑** 创建副本，再调整位置和姿态。原候选保留在工程中，方便回看。

如果已有完整的 Windows 便携包，解压后运行 `UW-Vision-Studio.exe`。在 **仿真验证 → 录制 → 回放 10 路示例** 可直接检查十路录像。离线图解、录像和报告样例由[打包脚本](scripts/package.ps1)生成。

## 如何判断需要几台相机

内置示例采用 2,500 × 800 × 500 mm 机体和水下标称视场 140° × 88° 的环视镜头。搜索允许参考原机位，环视上限设为 12 台，采用半嵌入安装。下表的台数均另加 1 台前向变焦主相机。

| 任务 | 需要检查的目标面 | 通过目标面的最少台数 | 近场盲区 ≤ 5% 时推荐 | 推荐方案近场盲区 |
| --- | --- | ---: | ---: | ---: |
| 水平环视 | 水平柱面 | 5 台 | 8 台 | 4.63% |
| 全方向覆盖 | 柱面、球面、海底面 | 8 台 | 9 台 | 4.75% |

全方向示例中，8 台已能看到指定目标面上的所有采样点，距壳 50 cm 内仍有 5.16% 的水体样点不可见。改用 9 台布局后，这一比例降至 4.75%。单看距壳 10 cm 以内，仍有 **22.63%** 的盲区。对贴近机体的操作，应单独设置重点作业区。

这些数值取决于候选机位、装配约束、光心和采样密度。空白工程从零生成候选，结果可能不同。详见[台数和覆盖率的计算口径](docs/user-guide.md#如何理解最少台数和推荐台数)。

## 设计与验证

| 任务 | 可用功能 |
| --- | --- |
| 建立工程 | 复用机器人、相机与补光灯型号，导入自包含 GLB，管理多套方案 |
| 检查安装 | [四视图与剖切](docs/guide/precision.png)、量距、镜像、禁装区、装配净距和出线预留 |
| 评估盲区 | [分层复核](docs/guide/risk.png)、双路覆盖、单路断流、逐点视线与[候选差异](docs/guide/changes.png) |
| 调整补光 | [灯位、调角和调光](docs/guide/lighting.png)，比较直接照度、功耗和近镜亮雾 |
| 验证成像 | 水底场景驾驶、同步视频墙、带机身的环视融合、[拼接质量检查](docs/guide/seams.png) |
| 归档交付 | 命名版本、工作区备份、可编辑 Word 报告、HTML 评估、CSV 机位清单和 JSON 数据 |

![水底管线巡检。左侧为外部场景，右侧为带机身的仿真深度融合，下方为各路相机原图](docs/guide/sim.png)

### 接入视频

- **本地文件或 RTSP** 需要支持 `showinfo` 的 FFmpeg。可设置 `UW_VISION_FFMPEG` 为可执行文件路径，也可将 `ffmpeg.exe` 放在程序旁的 `tools` 目录或加入 PATH。按 **F1** 查看本机环境。
- 在 **仿真验证 → 视频源** 按机位编号绑定输入，检查遮罩、时间偏移与组容差。通道状态显示解码后端、时差、跳帧和重连。地址会作为本机 FFmpeg 的进程参数传递，建议使用专用低权限账号。
- 实机彩色视频按参考面重投影。仿真深度只用于模拟场景。软件时间对齐无法验证曝光同步，真实视场、补光和装配需按[实机联调检查表](docs/user-guide.md#实机联调检查表)复核。

## 构建和测试

```powershell
cargo fmt -- --check
cargo test --release --locked
cargo clippy --release --locked --all-targets -- -D warnings
```

生成完整便携包还需要 PowerShell 7、带 libx264 的 FFmpeg、ffprobe 和可用的 GPU。用 Python 3.10+ 校验生成的 ZIP、报告、机位数据和示例媒体。

```powershell
pwsh -File scripts/package.ps1
python scripts/verify_release.py --complete
```

输出位于 `dist/UW-Vision-Studio-win-x64.zip`，同目录提供 SHA-256 校验文件。源码使用 Rust、egui、wgpu、Bevy ECS 和 SQLite。模块说明、性能复测及 RTSP 回环测试见[开发文档](docs/development.md)。
