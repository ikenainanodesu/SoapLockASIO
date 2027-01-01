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
  <code>Windows x64</code> &nbsp; <code>48 kHz</code> &nbsp; <code>Float32</code> &nbsp; <code>2 IN / 2 OUT</code>
</p>

<p align="center">
  <a href="https://github.com/ikenainanodesu/SoapLockASIO/releases/download/v0.1.2/SoapLockASIO-0.1.2-x64.msi"><strong>↓ 下载 v0.1.2 安装包</strong></a>
  &nbsp; · &nbsp; <a href="#快速开始">快速开始</a>
  &nbsp; · &nbsp; <a href="#读懂面板">读懂面板</a>
  &nbsp; · &nbsp; <a href="#从源码构建">从源码构建</a>
</p>

<p align="center">
  <img src="assets/readme/control-panel.png" width="688" alt="Soap Lock ASIO v0.1.2 深色 ASCII 标题栏，左图显示 NTP 偏移，右图显示每次刷新新增的迟到块"><br>
  <sub>本机回环测试截图。为演示右侧柱状图，测试宿主刻意延迟了音频回调。</sub>
</p>

## 快速开始

1. **安装驱动。** 完全退出占用 ASIO 的程序，包括托盘中的宿主。运行 [Windows x64 安装包](https://github.com/ikenainanodesu/SoapLockASIO/releases/download/v0.1.2/SoapLockASIO-0.1.2-x64.msi)，按 Windows 提示授权安装。
2. **选择设备。** 重新打开 64 位音频宿主，选择 **Soap Lock ASIO**，将采样率设为 **48,000 Hz**。建议从 **256 帧**开始，单个缓冲周期约 5.33 ms。
3. **启动音频流。** 打开宿主的 **ASIO Control Panel**。右上角出现 `[>] STREAMING` 即表示音频流已启动。只需要时钟时，音频路由可以留空。

> [!NOTE]
> 需要 Microsoft Visual C++ x64 运行库。v0.1.2 安装包未签名，可在[发布页](https://github.com/ikenainanodesu/SoapLockASIO/releases/tag/v0.1.2)核对 SHA-256。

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
| 多机使用同一时间参考 | 在各台电脑上配置同一可信 NTP 服务器、采样率和缓冲帧数。建议等到首次同步成功后再启动音频流。 |
| 双声道回环 | 送入 `Send L/R` 的音频会在下一个缓冲区出现在同一实例的 `Return L/R`。避免将 Return 直接接回自身的 Send，以免产生反馈。 |

支持 **64、128、256、512、1024、2048 帧**。如果迟到块持续增加，可先从 256 帧调到 512 帧，再观察右图。

<details>
<summary>NTP 地址格式与保存方式</summary>

地址栏接受主机名、IPv4 和 IPv6，不加协议前缀。默认端口为 UDP 123。以下地址仅演示格式，使用时请替换成自己的服务器。

| 地址类型 | 默认端口 | 自定义端口 |
| --- | --- | --- |
| 主机名 | `time.example.org` | `time.example.org:8123` |
| IPv4 | `192.0.2.10` | `192.0.2.10:8123` |
| IPv6 | `2001:db8::1` | `[2001:db8::1]:8123` |

**APPLY** 立即保存并应用，**OK** 保存并关闭，**CANCEL** 只放弃尚未应用的输入。配置写入 `%LOCALAPPDATA%\SoapLock\ntp.txt`。其他已打开的驱动实例需要重新加载才能读取新配置。

</details>

## 读懂面板

拖动深色标题栏可移动面板。点击 `[ X ]` 或按 **Esc**、**Alt+F4** 关闭窗口，和 **CANCEL** 一样，仅放弃尚未应用的输入。

**NTP SERVER** 输入框获得焦点时，两端的方括号会亮起。可在 `>` 后输入或粘贴地址，提示符不会写入配置。

面板每秒刷新一次，NTP 正常情况下每 **64 秒**轮询一次。判断最近是否出现调度问题看右图，判断时间参考是否可用看左上角状态。

| 状态 | 含义与建议 |
| --- | --- |
| `[~] LOCAL CLOCK` | 未设置服务器，按本机单调时钟运行。 |
| `[?] WAITING FOR NTP` | 已发送请求，等待首个有效响应。 |
| `[*] NTP SYNCHRONIZED` | 已获得有效样本。右上方的 Last reply 显示距上次成功响应的时间。 |
| `[!] LOCAL CLOCK` | 尚未收到有效响应。根据错误提示检查域名解析、UDP 端口和服务器状态。 |
| `[!] HOLDOVER` | 最近一次请求失败，暂时沿用此前的频率估计。面板保留上次读数，离线越久误差可能越大。 |

**左图 · RAW OFFSET**　每个 `*` 代表一个有效回包的原始偏移，最近 8 个样本从左到右排列。上方 **OFFSET** 显示模型估计值，**RTT** 是最近一次往返时延。**DRIFT** 至少需要两个间隔足够的合格样本，数据不足时显示 `—`。

**右图 · NEW LATE BLOCKS**　每列对应一次刷新，保留最近 30 次。下划线 `_` 表示本次没有新增迟到块，`#` 的高度按图中峰值缩放，空白表示尚未观测。上方 **LATE BLOCKS** 是当前实例累计错过的调度周期数。

> [!IMPORTANT]
> **OFFSET** 包含创建实例时本机时间与服务器的差值，不能直接用来判断两台电脑的实际音频输出误差。驱动不会修改 Windows 系统时间。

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

脚本离线运行 Rust 单元测试，构建 Release DLL，使用 Python 宿主测试双声道回环、双缓冲重建、采样位置和两种 ASIO 回调。随后通过 MakeCab 与 Windows Installer 生成 `dist\SoapLockASIO-0.1.2-x64.msi`，预检安装计划并复测包内 DLL。默认使用临时配置，不注册驱动，不访问外部时间服务器。

[Windows 构建工作流](https://github.com/ikenainanodesu/SoapLockASIO/actions/workflows/windows.yml) 会在独立运行器上安装、测试并卸载 MSI，成功后上传构建产物。

<details>
<summary>预览面板与运行集成测试</summary>

以下命令需要 Windows 桌面环境，均不会安装驱动。

```powershell
# 手动预览，使用当前用户配置。应用地址会发送 NTP 请求。
python.exe .\tests\host.py .\dist\soap_lock_asio.dll --panel

# 在临时配置中用本机模拟服务器验证面板、错误回包与本地回退。
python.exe .\tests\panel.py .\dist\soap_lock_asio.dll

# 从 MSI 解出 DLL 后运行宿主与面板测试。
python.exe .\tests\installer.py --panel
```

也可执行 `.\scripts\build.ps1 -Panel` 在构建时打开真实面板。自动化面板测试使用本机临时 UDP 端口，不占用标准 NTP 端口。Rust 中的 8 小时仿真采用恒定 55 ppm 偏差、理想 64 秒轮询和无抖动时间戳，不能替代双机实测。

</details>

## 许可与致谢

项目原创代码与文档采用 [MIT 许可证](LICENSE)。DLL 内嵌项目许可与[第三方声明](THIRD_PARTY_NOTICES.txt)，其中包括 Rust 运行时相关许可。

**面板字体**　[Maple Mono v8.1](https://github.com/subframe7536/maple-font/releases/tag/v8.1) · TTF AutoHint Regular / Bold · Copyright 2022 The Maple Mono Project Authors。字体随 DLL 加载，无需系统安装，按 [SIL Open Font License 1.1](assets/maple-mono/LICENSE.txt) 分发。

ASIO 是 Steinberg Media Technologies GmbH 的注册商标。本项目独立开发，未捆绑 [Steinberg ASIO SDK](https://www.steinberg.net/developers/)。
