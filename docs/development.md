# 开发与复验

## 代码结构

原生界面为 egui / eframe。Bevy App 与 ECS 驱动固定步长运动，wgpu 负责多路离屏渲染、镜头映射、参考面和深度融合。图像使用同一 GPU 设备的纹理数组。几何计算使用独立三角网格 BVH 与有限圆柱遮挡。

| 范围 | 主要模块 |
| --- | --- |
| 工程和设备库 | `app`、`home`、`wizard`、`library`、`catalog`、`store`、`archive` |
| 机体、光学与装配 | `model`、`mesh`、`spatial`、`mechanics`、`calibration` |
| 布局与覆盖 | `solver`、`analysis`、`risk`、`delta`、`lighting` |
| 工作台 | `workbench`、`editor`、`precision`、`compare`、`trace` |
| 仿真与融合 | `sim`、`gpu`、`view.wgsl`、`monitor`、`quality` |
| 视频和回放 | `decoder`、`video`、`record`、`field`、`media_ui` |
| 报告与测试 | `report`、`word`、`docx`、`plate`、`verify`、`shots` |

机体坐标为 X 向前、Y 向左、Z 向上。安装位置和姿态按毫米与角度保存，渲染使用米和弧度。相机后端面中心、光心和灯的出光面中心是不同的基准。修改投影时应一起检查 CPU 可见性和 GPU 画面。

## 在仓库根目录构建与验证

~~~powershell
cargo fmt -- --check
cargo build --release --locked
cargo test --release --locked
cargo clippy --release --locked --all-targets -- -D warnings
pwsh -File scripts/package.ps1
python scripts/verify_release.py --complete
~~~

普通构建只需要 Rust 和 Windows 的 MSVC 构建工具。打包使用 PowerShell 7，并要求 PATH 中有支持 libx264、showinfo 的 FFmpeg 和 ffprobe。生成样例需要可用的 Vulkan 或 DirectX 12 显卡。校验脚本使用 Python 3.10 或更新版本的标准库。

打包会在 `dist/` 下创建便携目录、ZIP 和 SHA-256 文件。脚本会重新求解示例工程，核对与 `assets/initial.uwv` 的一致性，生成两套 HTML 分析、Word 汇总、十路测试片和回放数据。接着在隔离目录录制操作演示，将字幕时间写入离线图解。演示视频、截图核对和临时录制保存在 `out/` 或 `dist/`，这些目录不提交到仓库。打包前请保留足够的临时空间。

仅重新录制演示可执行 `pwsh -File scripts/tour.ps1`，需要上一次打包生成的便携目录及十路录像。新视频与图解写入 `out/tour/`，再次打包才会更新 ZIP。执行 `python scripts/verify_release.py --complete` 时应保留同一次打包的 `out/tour/` 目录。

附加检查可用 `pwsh -File scripts/benchmark.ps1` 测量两套方案、四档画质的提交间隔和 GPU 内存。仓库中的 [性能数据](benchmarks/performance.csv) 仅代表参考机上的仿真渲染。可选的 `node scripts/verify_guide.cjs` 需要 Node.js、可解析的 Playwright 模块及 Edge，逐一检查操作图解中的标记和章节。

## 命令行检查

在解压后的程序目录，可用 PowerShell 的 Start-Process 等待验证结束。

~~~powershell
Start-Process -FilePath .\UW-Vision-Studio.exe -ArgumentList '--report --project examples/ARV-2500.uwv --plan 2 --out assessment' -Wait -WindowStyle Hidden
Start-Process -FilePath .\UW-Vision-Studio.exe -ArgumentList '--screens --out qa-ui' -Wait -WindowStyle Hidden
Start-Process -FilePath .\UW-Vision-Studio.exe -ArgumentList '--window-test --audit-ui --out qa-window' -Wait -WindowStyle Hidden
Start-Process -FilePath .\UW-Vision-Studio.exe -ArgumentList '--verify --quality 2 --out qa' -Wait -WindowStyle Hidden
Start-Process -FilePath .\UW-Vision-Studio.exe -ArgumentList '--window-test --seconds 52 --quality 3 --out window' -Wait -WindowStyle Hidden
Start-Process -FilePath .\UW-Vision-Studio.exe -ArgumentList '--window-test --meter --project examples/ARV-2500.uwv --plan 2 --seconds 48 --quality 3 --out measured' -Wait -WindowStyle Hidden
Start-Process -FilePath .\UW-Vision-Studio.exe -ArgumentList '--replay "采集包目录" --mode bowl --out replay' -Wait -WindowStyle Hidden
Start-Process -FilePath .\UW-Vision-Studio.exe -ArgumentList '--word --project examples/ARV-2500.uwv --quality 1 --out qa-word' -Wait -WindowStyle Hidden
Start-Process -FilePath .\UW-Vision-Studio.exe -ArgumentList '--calibrate examples/rays-synthetic-640x360.csv --width 640 --height 360 --out qa-lens' -Wait -WindowStyle Hidden
Start-Process -FilePath .\UW-Vision-Studio.exe -ArgumentList '--check-players --offline-only --out qa-offline' -Wait -WindowStyle Hidden
Start-Process -FilePath .\UW-Vision-Studio.exe -ArgumentList '--check-players --cycles 3 --backend 0 --out qa-decode' -Wait -WindowStyle Hidden
Start-Process -FilePath .\UW-Vision-Studio.exe -ArgumentList '--interaction --with-take --with-media --out qa-click' -Wait -WindowStyle Hidden
~~~

`--verify` 输出画面及离屏耗时，`--window-test` 使用隔离数据目录记录原生界面渲染提交间隔，`--screens` 检查生产界面并驱动交互，`--examples` 重建示例工程。quality 0 至 3 对应四档。命令行重新融合支持 bowl、flat、ring、sphere，输入为同步抓帧目录。深度模式的抓帧只保存颜色，重新融合默认使用碗面。完整录像使用 .uwrec 和配套目录，与 `--replay` 的单帧采集包分开。

`--check-players` 默认从程序旁示例目录读取匹配的录像和十路测试片。仅测录像可加 `--offline-only`。后端 0、1、2、3 依次为自动、CPU、D3D11VA、CUDA，后两者需要相应硬件和驱动。初始化失败时检查实际回退后端。`--interaction` 使用隔离环境执行界面操作回归，加 `--with-take` 覆盖录像，加 `--with-media` 需要 FFmpeg。命令行验证宜把 `UW_VISION_HOME` 指向新的测试目录。独立运行 `--word` 默认导出全工程，增加 `--plan 2` 可只导出第二套方案。

开发机可用 `python scripts/test_rtsp.py dist/UW-Vision-Studio/UW-Vision-Studio.exe out/loopback --channels 10 --quality 1 --backend 0 --seconds 60` 复现持续回环验证。脚本只在 127.0.0.1 临时提供 H.264 测试卡，第 50 帧时结束首轮连接。可选 `--sync-ms 10` 设定 ±10 ms 组容差。使用严格容差时，可能无法凑齐全部机位完成回环检查。完整记录含启动和重连，after-6s.json 单独统计第 6 秒后的分组与时差。该测试验证本机解码、对齐、断流清理和重连，不能据此推断实机时钟和网络状况。
