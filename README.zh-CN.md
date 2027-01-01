<p align="center">
  <a href="README.md" lang="en">English</a> &nbsp; · &nbsp; <strong>简体中文</strong>
</p>

<p align="center">
  <img src="assets/readme/soap-lock.png" width="120" height="120" alt="Soap Lock 像素标志，锁体中嵌有音频波形">
</p>

<h1 align="center">Soap Lock ASIO</h1>

<p align="center">
  <a href="https://github.com/ikenainanodesu/SoapLockASIO/actions/workflows/windows.yml?query=branch%3Amain"><img src="https://img.shields.io/github/actions/workflow/status/ikenainanodesu/SoapLockASIO/windows.yml?branch=main&amp;style=flat-square&amp;label=Windows%20CI&amp;labelColor=1c2926" alt="主分支 Windows CI 状态"></a>
  <a href="https://github.com/ikenainanodesu/SoapLockASIO/releases/latest"><img src="https://img.shields.io/github/v/release/ikenainanodesu/SoapLockASIO?style=flat-square&amp;label=release&amp;labelColor=1c2926&amp;color=16776f" alt="最新正式版本"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/ikenainanodesu/SoapLockASIO?style=flat-square&amp;label=license&amp;labelColor=1c2926&amp;color=47652d" alt="项目许可证"></a>
</p>

<p align="center">
  为 Windows 音频矩阵提供持续运行的虚拟时钟和双声道回环。<br>
  可独立使用本地时钟，也可通过 NTP 校正音频调度节拍。
</p>

<p align="center">
  <code>Windows x64</code> &nbsp; <code>44.1–192 kHz</code> &nbsp; <code>Float32</code> &nbsp; <code>2 IN / 2 OUT</code>
</p>

<p align="center">
  <a href="https://github.com/ikenainanodesu/SoapLockASIO/releases/latest"><strong>↓ 下载已发布的安装包</strong></a>
  &nbsp; · &nbsp; <a href="#快速开始">快速开始</a>
  &nbsp; · &nbsp; <a href="#读懂面板">读懂面板</a>
  &nbsp; · &nbsp; <a href="#从源码构建">从源码构建</a>
</p>

<p align="center">
  <img src="assets/readme/overview.png" width="688" alt="Soap Lock ASIO 控制面板，NTP 地址下方可选择采样率和缓冲大小"><br>
  <sub>本机回环测试截图。为演示右侧柱状图，测试宿主刻意延迟了音频回调。</sub>
</p>

## 快速开始

1. **安装驱动。** 完全退出占用 ASIO 的程序，包括托盘中的宿主。运行 Windows x64 安装包，按 Windows 提示授权安装。诊断页需要 v0.2.0 或更高版本，可[从源码构建](#从源码构建)。
2. **选择设备。** 在 64 位音频宿主中选择 **Soap Lock ASIO**，打开控制面板，选择 **SAMPLE RATE** 和 **BUFFER**，点击 **APPLY**。默认 **48,000 Hz / 256 smp**，每块约 5.33 ms。
3. **启动音频流。** 打开宿主的 **ASIO Control Panel**。右上角出现 `[>] STREAMING` 即表示音频流已启动。只需要时钟时，音频路由可以留空。

> [!NOTE]
> 需要 Microsoft Visual C++ x64 运行库。本地构建的安装包未签名。

<details>
<summary>从旧版升级或卸载</summary>

- **旧版 MSI**　直接运行新版安装包，保留当前用户的 NTP 配置。
- **旧版 PowerShell 脚本**　先用旧版 `setup.ps1 -Uninstall` 移除旧驱动，再安装 MSI。
- **卸载 MSI**　在 Windows「设置 → 应用 → 已安装的应用」中卸载 **Soap Lock ASIO**。卸载会保留 NTP 地址，请勿再用旧脚本删除驱动。

安装程序将 DLL 写入 `%ProgramFiles%\Soap Lock ASIO`，并完成 64 位 ASIO 和 COM 注册，无需手动运行 `regsvr32`。

</details>

## 选择时钟与路由

| 使用场景 | 设置方法 |
| --- | --- |
| 单机提供时钟 | 清空 **NTP SERVER**，点击 **APPLY**，保持宿主音频流运行。 |
| 多机使用同一时间参考 | 在各台电脑上配置同一可信 NTP 服务器、采样率和缓冲帧数。建议等到出现 **LOCKED** 后再启动音频流。 |
| 双声道回环 | 送入 `Send L/R` 的音频会在下一个缓冲区出现在同一实例的 `Return L/R`。避免将 Return 直接接回自身的 Send，以免产生反馈。 |

### 采样率与缓冲大小

- **SAMPLE RATE** 可选 44,100、48,000、88,200、96,000、176,400、192,000 Hz。
- **BUFFER** 可选 64、128、256、512、1024、2048 smp，表示每通道每块的采样数。亮绿色方括号标出选择，左下角预览单块时长。若迟到块持续增加，可先从 256 调到 512 smp。

**APPLY** 保存选择，**OK** 保存并关闭，**CANCEL** 放弃未应用的修改。音频偏好保存在 `%LOCALAPPDATA%\SoapLock\audio.txt`。仅修改音频参数会保留 NTP 同步记录。

播放时，顶部显示实际参数。修改后驱动会请求宿主重建缓冲区。若出现 **HOST DIFFERS**，请在宿主中选择相同参数或重新打开设备。宿主可覆盖面板偏好，正在播放的音频流会沿用原参数直到停止。

<details>
<summary>NTP 地址格式与保存方式</summary>

地址栏接受主机名、IPv4 和 IPv6，不加协议前缀。默认端口为 UDP 123。以下地址仅演示格式，使用时请替换成自己的服务器。

| 地址类型 | 默认端口 | 自定义端口 |
| --- | --- | --- |
| 主机名 | `time.example.org` | `time.example.org:8123` |
| IPv4 | `192.0.2.10` | `192.0.2.10:8123` |
| IPv6 | `2001:db8::1` | `[2001:db8::1]:8123` |

NTP 地址写入 `%LOCALAPPDATA%\SoapLock\ntp.txt`。其他已打开的驱动实例需要重新加载才能读取新配置。

</details>

## 读懂面板

拖动深色标题栏可移动面板。点击 `[ X ]` 或按 **Esc**、**Alt+F4** 关闭窗口，和 **CANCEL** 一样，仅放弃尚未应用的输入。

**NTP SERVER** 输入框获得焦点时，两端的方括号会亮起。可在 `>` 后输入或粘贴地址，提示符不会写入配置。

面板每秒刷新一次。驱动通常每 **64 秒**向服务器问一次时间。先看左上角的状态和右边的原因，再看 **LATE BLOCKS**。即使现在节拍已经稳定，先前漏过的块也会留在计数里。

| 状态 | 含义与建议 |
| --- | --- |
| `[~] LOCAL` | 未设置服务器，按本机时钟播放。 |
| `[?] ACQUIRING` | 已设置服务器，正在等第一次有效回复。 |
| `[+] LEARNING` | 正在积累样本。前两次回复后都可能出现，顺利时约两分钟后才有第三个样本。 |
| `[*] LOCKED` | 目前的时间参考稳定。播放时还会检查驱动有没有跟上节拍。 |
| `[!] HOLDOVER` | 上一次请求失败，或超过 96 秒没收到新回复。驱动暂时沿用上次估计，离线越久误差可能越大。 |
| `[!] DEGRADED` | 当前有异常。看右边的提示，可能是服务器一直没回、回包不稳定、播放刚刚漏拍，或宿主已超过一秒没完成回调。 |

**左图 · RAW OFFSET**　每个 `*` 代表一个有效回包的原始偏移，最近 8 个样本从左到右排列。上方 **OFFSET** 显示模型估计值，**RTT** 是最近一次往返时延。**DRIFT** 至少需要两个间隔足够的合格样本，数据不足时显示 `—`。

**右图 · NEW LATE BLOCKS**　每列对应一次刷新，保留最近 30 次。下划线 `_` 表示本次没有新增迟到块，`#` 的高度按图中峰值缩放，空白表示尚未观测。上方 **LATE BLOCKS** 是当前实例累计错过的调度周期数。

> [!IMPORTANT]
> **OFFSET** 包含创建实例时本机时间与服务器的差值，不能直接用来判断两台电脑的实际音频输出误差。驱动不会修改 Windows 系统时间。

### 看懂诊断页

点击标题栏的 **[ DIAGNOSTICS ]** 查看详情，点击 **[ OVERVIEW ]** 返回。切页不会应用修改。关闭面板后驱动仍会统计，重新打开就能查看。下图来自本机模拟授时测试，宿主故意卡了一次。

<p align="center">
  <img src="assets/readme/diagnostics.png" width="688" alt="实际诊断面板，时钟已恢复稳定，仍能看到之前漏了四块">
</p>

- **漏了多少**　左上 **ALL RUNS** 从打开这台虚拟设备开始累计。**Blocks** 是跳过的调度周期，**Frames** 是折合的每通道采样数，**Time missed** 是对应的时间。比如 48 kHz、256 帧时漏 4 块，合计约 21.33 毫秒。换档前后的时间分别算。**Last miss** 显示距最近一次漏拍过了多久。
- **现在稳不稳**　**LIVE** 显示这次播放的参数、漏拍数和连续多久没漏拍。停止后 **LAST RUN** 保留最后一轮的结果，再次播放时这一组从头算。**Timer** 显示最近实际使用的等待方式，**HI-RES** 为高精度，**SLEEP** 为普通等待。**MMCSS** 显示 Windows 是否给播放线程启用了 **PRO AUDIO** 优先级。
- **卡得多严重**　右栏取最近最多 1024 次回调间隔。**Interval** 是相邻两次回调之间的时间，**Jitter** 是这个时间偏离正常块时长的绝对值。**P95 / P99** 表示至少 95% / 99% 的读数不超过该值。**Peak jitter** 保留本轮最严重的一次，即使它已经离开这个窗口。没有数据时显示 `—`。
- **校了多少**　**Rate trim** 是驱动实际把节拍调快或调慢了多少，**Phase error** 是校正前还差多少时间。**NTP samples used** 显示参与估算的样本数和收到的有效样本数，**NTP fit error** 显示参与估算的样本偏离趋势的最大值。

**LOCKED** 只说明当前状态。驱动继续按顺序交付音频，漏拍后不会擅自丢掉音频来追赶，也不能用这组读数判断两台电脑是否播放到同一个采样位置。

<details>
<summary>0.2.0 怎样判断稳定</summary>

在最近 8 个有效回包中，保留往返时间比最快一次多不超过 3 毫秒的样本。至少 3 个合格样本、能够估计频偏、最新样本合格、频偏在 ±200 ppm 以内、最大拟合误差不超过 0.5 毫秒，才认为参考稳定。间隔超过 256 秒后收到新样本，会重新学习。

播放时还要求当前参考已用于调度，相位差不超过四分之一块且不超过 0.5 毫秒。漏拍后要连续 5 秒不再漏拍，警告才会消失。上述数字是本版的提示条件。多机精度需要另外测量。

</details>

<details>
<summary>时钟算法、适用边界与双机测量</summary>

- 后台线程按 [RFC 5905](https://www.rfc-editor.org/rfc/rfc5905) 进行 NTPv4 单播四时间戳交换，校验响应模式、版本、请求匹配、闰秒指示、层级和 RTT。遇到 Kiss-o'-Death 会延长轮询间隔。客户端仅使用一台服务器且不做身份认证，建议使用同一有线局域网内的可信服务器。
- 从最近 8 个样本中筛选低延迟数据，线性回归估计频率偏差，限制在 ±200 ppm。首次取得参考时选择最近的缓冲区边界，此后连续累积校正量，总速率微调限制在 ±300 ppm。
- 音频线程使用高精度等待计时器和 MMCSS Pro Audio，失败时退回普通线程等待。线程不做 DNS、网络收发或文件读写。ASIO 时间戳使用本机 QPC 纳秒值，每次启动采样位置从 0 递增，迟到时跳过过期周期。
- 驱动只对齐周期与块内相位，无法识别相差整数个缓冲区的时间线。不提供跨机同时启动、网络音频传输、跨进程共享、物理声卡时钟控制、重采样或 WDM/WASAPI 端点。

**双机测量**　网络路径不对称、系统调度和宿主行为都会影响精度。若验收目标为 8 小时相对漂移不超过 5 ms，在 48 kHz 下对应 240 帧。建议使用独立公共参考时钟做时间戳插值，或共同采集脉冲，扣除初始样本差后记录最大偏差、丢失周期、断网恢复时间和 CPU 占用。仅比较 256 帧的回调序号无法验证该目标。项目不保证采样级同步或固定漂移上限。

</details>

## 从源码构建

准备 [Rust stable MSVC x64](https://rust-lang.org/install)、Visual Studio「使用 C++ 的桌面开发」工作负载（含 x64 MSVC 和 Windows SDK）及 64 位 Python 3.10 或更高版本。在仓库根目录打开 64 位 PowerShell，执行

```powershell
.\scripts\build.ps1
```

脚本离线运行 Rust 单元测试，构建 Release DLL，使用 Python 宿主测试采样率切换、双声道回环、双缓冲重建、采样位置和两种 ASIO 回调。随后通过 MakeCab 与 Windows Installer 生成 `dist\SoapLockASIO-0.2.0-x64.msi`，预检安装计划并复测包内 DLL。默认使用临时配置，不注册驱动，不访问外部时间服务器。

[Windows 构建工作流](https://github.com/ikenainanodesu/SoapLockASIO/actions/workflows/windows.yml) 会在独立运行器上安装、测试并卸载 MSI，成功后上传构建产物。

<details>
<summary>预览面板与运行集成测试</summary>

以下命令需要 Windows 桌面环境，均不会安装驱动。

```powershell
# 手动预览，使用当前用户配置。应用地址会发送 NTP 请求。
python.exe .\tests\host.py .\dist\soap_lock_asio.dll --panel

# 在临时配置中用本机模拟服务器验证面板、错误回包与本地回退。
python.exe .\tests\panel.py .\dist\soap_lock_asio.dll

# 人为放慢一次回调，核对跨档位漏拍数和面板里的时间。
python.exe .\tests\diagnostics.py .\dist\soap_lock_asio.dll

# 按正常轮询间隔等五次请求，检查学习、锁定、漏拍、漏回和恢复，约需四分半。
python.exe .\tests\diagnostics.py .\dist\soap_lock_asio.dll --clock

# 从 MSI 解出 DLL 后运行宿主、面板和快速诊断测试。
python.exe .\tests\installer.py --panel
```

也可执行 `.\scripts\build.ps1 -Panel` 在构建时打开真实面板。自动化面板测试使用本机临时 UDP 端口，不占用标准 NTP 端口。Rust 中的 8 小时仿真采用恒定 55 ppm 偏差、理想 64 秒轮询和无抖动时间戳，不能替代双机实测。

</details>

## 许可与致谢

项目原创代码与文档采用 [MIT 许可证](LICENSE)。DLL 内嵌项目许可与[第三方声明](THIRD_PARTY_NOTICES.txt)，其中包括 Rust 运行时相关许可。

**面板字体**　[Maple Mono v8.1](https://github.com/subframe7536/maple-font/releases/tag/v8.1) · TTF AutoHint Regular / Bold · Copyright 2022 The Maple Mono Project Authors。字体随 DLL 加载，无需系统安装，按 [SIL Open Font License 1.1](assets/maple-mono/LICENSE.txt) 分发。

ASIO 是 Steinberg Media Technologies GmbH 的注册商标。本项目独立开发，未捆绑 [Steinberg ASIO SDK](https://www.steinberg.net/developers/)。
