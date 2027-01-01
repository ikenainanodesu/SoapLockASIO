# Soap Lock ASIO 0.1.1

Windows x64 用户态虚拟 ASIO 设备，用 Rust 实现。适合给音频矩阵提供一个持续运行的时钟源。支持 48 kHz、Float32、2 入 2 出，缓冲区可选 64、128、256、512、1024 或 2048 帧。建议从 256 帧开始。

## 快速安装

关闭正在使用 ASIO 的程序，双击 `SoapLockASIO-0.1.1-x64.msi` 并确认 Windows 提权提示。无需手动运行脚本。重新打开 64 位宿主后选择 **Soap Lock ASIO**。此版本未做代码签名。目标电脑需要 Microsoft Visual C++ x64 运行库。

若之前使用旧版 PowerShell 脚本安装，先运行旧版 `setup.ps1 -Uninstall`，再安装 MSI。使用 MSI 安装后，从 Windows 的“设置 → 应用 → 已安装的应用”卸载 **Soap Lock ASIO**，不要再用旧脚本删除驱动。卸载保留当前用户的 NTP 地址。

## 从源码构建

安装 [Rust stable MSVC x64](https://rust-lang.org/install)、Visual Studio 的“使用 C++ 的桌面开发”工作负载（含 x64 MSVC 和 Windows SDK）、64 位 Python 3.10 或更高版本。在仓库根目录的 64 位 PowerShell 中执行

```powershell
.\scripts\build.ps1
```

脚本离线运行 Cargo 单元测试、生成 Release DLL，然后用 Python 测试宿主直接调用 DLL 的 COM 类工厂。测试覆盖启动、停止、重建双缓冲、采样位置、双声道回环以及两种 ASIO 回调。默认使用临时配置，不注册驱动，不访问外部时间服务器。测试通过后生成 `dist` 目录。

加上 `-Panel` 可以在注册前打开真实控制面板。这时使用当前用户的配置，保存地址会发出 NTP 请求。也可以在构建后执行

```powershell
python.exe .\tests\host.py .\dist\soap_lock_asio.dll --panel
```

构建脚本通过 Windows 自带的 MakeCab 和 Windows Installer 接口封装 `dist\SoapLockASIO-0.1.1-x64.msi`，自动预检安装条件、目标目录、注册表项和文件内容，并用解出的 DLL 复测音频回调。运行 `python.exe .\tests\installer.py --panel` 可进一步对包内驱动执行控制面板回环测试。以上操作不会在本机安装驱动。

若仓库托管到 GitHub，Windows 工作流会在推送和拉取请求时构建并上传测试通过的安装包。

## 安装和使用

1. 按上面的快速安装步骤安装 MSI。安装程序将 DLL 复制到 `%ProgramFiles%\Soap Lock ASIO`，写入本机 64 位 ASIO 和 COM 注册表项。无需运行 regsvr32。
2. 重新打开 64 位宿主，选择 **Soap Lock ASIO**，设置 48000 Hz 和 256 帧，打开 **ASIO Control Panel**。
3. 在 **NTP server** 中填入可信时间服务器的地址，例如 `192.0.2.10`、`time.example.org` 或 `2001:db8::1`（示例地址需替换）。默认 UDP 123。自定义端口可写作 `time.example.org:8123` 或 `[2001:db8::1]:8123`，不填协议前缀。点击 **Apply** 后等待状态刷新，点击 **OK** 保存并关闭。清空地址后应用可切回本地时钟。
4. 多台电脑应使用相同的服务器、采样率和缓冲区大小。首次获得有效回复后再启动音频，更容易直接对齐缓冲区边界。只需要时钟时，保持所有音频路由为空，并确保宿主持续运行音频流。
5. 验证回环时，输出 Send L/R 会在下一个缓冲区出现在同一实例的 Return L/R。256 帧约为 5.33 ms。避免把 Return 再直接送回自身 Send，以免产生反馈。

配置保存在 `%LOCALAPPDATA%\SoapLock\ntp.txt`。Apply 立即生效，Cancel 只放弃尚未应用的输入。其他已打开的驱动实例要重新加载才会读取新配置。

## 如何判断是否在同步

控制面板采用 ASCII 终端风格。右上角显示音频流状态和宿主实际分配的缓冲帧数。尚未创建缓冲区时显示 `--`。面板每秒刷新一次，NTP 正常轮询间隔仍为 64 秒。

左图 **RAW OFFSET** 用 `*` 标记最近最多 8 个有效回包的原始偏移，按回包顺序从左到右排列。上方 **OFFSET** 是最近一次采样时的模型估计值，可能与原始值不同。只有一个样本时仅显示一个点。右图 **NEW LATE BLOCKS** 显示打开面板后最近 30 次刷新各自新增的迟到块，`_` 表示零，`#` 的高度按窗口内峰值缩放。尚未观测的区间留空。

| 面板状态 | 含义 |
| --- | --- |
| Local clock | 未配置服务器，按本机单调时钟运行 |
| Waiting for NTP | 等待首个响应 |
| NTP synchronized | 显示估算的服务器相对本地时间基准的偏移、最近一次 RTT、估算频率偏差及距上次响应的秒数 |
| Local clock 加错误信息 | 还没有有效响应，检查 DNS、UDP 123、服务器同步状态 |
| Holdover | 本次请求失败，沿用之前的频率估计，离线越久误差可能越大 |
| Late blocks | 该实例错过的调度周期总数。持续增长时先增加缓冲区并检查系统负载 |

偏移值包含创建实例时 Windows 时钟与服务器的差值。它不是两台电脑实际输出之间的误差。面板的 ppm 是频率估计，至少需要 2 个间隔足够的合格样本，正常情况下约 64 秒才会更新。在此之前 DRIFT 显示 `—`。Holdover 状态下保留上次有效读数，同时显示错误原因和读数年龄。

面板内嵌 [Maple Mono v8.1](https://github.com/subframe7536/maple-font/releases/tag/v8.1) 的 TTF AutoHint Regular 与 Bold 字体，随面板加载和释放，无需系统安装。Copyright 2022 The Maple Mono Project Authors，依据 SIL Open Font License 1.1 分发。完整许可文本见 [LICENSE.txt](assets/maple-mono/LICENSE.txt)，同时嵌入 DLL。

## 时钟实现与边界

- 后台线程使用 NTPv4 单播四时间戳交换，每 64 秒采样。检查服务器模式、版本、请求匹配、闰秒指示、层级和 RTT。收到 Kiss-o'-Death 后延长轮询周期。协议细节见 [RFC 5905](https://www.rfc-editor.org/rfc/rfc5905)。
- 在最近 8 个样本中筛选低延迟数据，线性回归估计频率偏差，限制在 ±200 ppm。调度器首次获取参考时选择最近的缓冲区边界，此后连续累积校正量，总速率微调限制在 ±300 ppm。音频线程不做 DNS、网络收发或文件读写。
- 使用高精度等待计时器和 MMCSS Pro Audio，失败时退回普通线程等待。ASIO 时间戳使用本机 QPC 纳秒值，每次开始播放采样位置从 0 递增。NTP 不修改 Windows 时间。迟到时跳过过期的调度周期，避免突发密集回调。
- 当前实现只对齐周期和块内相位，无法区分相差整数个缓冲区的时间线。没有跨机同时启动、音频网络传输、跨进程共享、物理声卡时钟控制、重采样或 WDM/WASAPI 端点。只支持 64 位宿主。
- 这是单服务器、未认证的 SNTP 客户端，建议使用同一有线局域网的可信服务器。网络路径不对称、系统调度和宿主行为都会影响精度。没有保证采样级同步或 8 小时漂移上限。

## 本机集成测试

在有桌面的 Windows 环境中执行 `python.exe .\tests\panel.py .\dist\soap_lock_asio.dll`。此测试会短暂打开测试宿主自己的控制面板，在隔离的临时用户目录中设置回环地址，检查收到本地模拟服务器回复后能显示 RTT，再清空地址并验证本地模式。测试使用本机回环地址的临时 UDP 端口，不会占用标准 NTP 端口。

Rust 测试中的 8 小时仿真使用恒定 55 ppm 偏差、理想 64 秒轮询与无抖动时间戳，检查长时间累计误差和整块错位。它不能代替下面的实际测量。

## 双机验收建议

先在两台电脑上保持空路由运行，观察 NTP 状态和 Late blocks。若要验收 8 小时相对漂移不超过 5 ms，可分别记录宿主累计采样位置和独立公共参考时钟，在对应参考时刻扣除起始样本差。48 kHz 下 5 ms 等于 240 帧，使用时间戳插值或共同采集的脉冲测量，直接比较两个 256 帧回调序号无法验证这一指标。记录最大偏差、丢失周期、断网恢复时间与 CPU 占用。
