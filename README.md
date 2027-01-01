<p align="center">
  <strong>English</strong> &nbsp; · &nbsp; <a href="README.zh-CN.md" lang="zh-CN">简体中文</a>
</p>

<p align="center">
  <img src="assets/readme/soap-lock.png" width="120" height="120" alt="Soap Lock pixel logo with an audio waveform inside a padlock">
</p>

<h1 align="center">Soap Lock ASIO</h1>

<p align="center">
  <a href="https://github.com/ikenainanodesu/SoapLockASIO/actions/workflows/windows.yml?query=branch%3Amain"><img src="https://img.shields.io/github/actions/workflow/status/ikenainanodesu/SoapLockASIO/windows.yml?branch=main&amp;style=flat-square&amp;label=Windows%20CI&amp;labelColor=1c2926" alt="Windows CI status on main"></a>
  <a href="https://github.com/ikenainanodesu/SoapLockASIO/releases/latest"><img src="https://img.shields.io/github/v/release/ikenainanodesu/SoapLockASIO?style=flat-square&amp;label=release&amp;labelColor=1c2926&amp;color=16776f" alt="Latest stable release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/ikenainanodesu/SoapLockASIO?style=flat-square&amp;label=license&amp;labelColor=1c2926&amp;color=47652d" alt="Project license"></a>
</p>

<p align="center">
  A virtual ASIO driver that provides a continuous clock and stereo loopback for Windows audio routers.<br>
  Run on the local clock or use NTP to keep buffer scheduling aligned with a shared time reference.
</p>

<p align="center">
  <code>Windows x64</code> &nbsp; <code>48 kHz</code> &nbsp; <code>Float32</code> &nbsp; <code>2 IN / 2 OUT</code>
</p>

<p align="center">
  <a href="https://github.com/ikenainanodesu/SoapLockASIO/releases/download/v0.1.2/SoapLockASIO-0.1.2-x64.msi"><strong>↓ Download v0.1.2 MSI</strong></a>
  &nbsp; · &nbsp; <a href="#quick-start">Quick start</a>
  &nbsp; · &nbsp; <a href="#reading-the-control-panel">Control panel</a>
  &nbsp; · &nbsp; <a href="#build-from-source">Build from source</a>
</p>

<p align="center">
  <img src="assets/readme/control-panel.png" width="688" alt="Soap Lock ASIO v0.1.2 with a dark ASCII title bar, NTP offsets on the left and new late blocks on the right"><br>
  <sub>Local loopback test. The test host deliberately delayed audio callbacks to demonstrate the late-block chart.</sub>
</p>

## Quick start

1. **Install the driver.** Quit all applications using ASIO, including any still running in the system tray. Run the [Windows x64 installer](https://github.com/ikenainanodesu/SoapLockASIO/releases/download/v0.1.2/SoapLockASIO-0.1.2-x64.msi) and approve the Windows elevation prompt.
2. **Select the device.** Reopen your 64-bit audio host, choose **Soap Lock ASIO**, and set the sample rate to **48,000 Hz**. Start with **256 frames** for a buffer period of about 5.33 ms.
3. **Start the audio stream.** Open the host’s **ASIO Control Panel**. Look for `[>] STREAMING` in the upper right. If you only need the clock, leave the audio routes empty and keep the stream running.

> [!NOTE]
> The driver requires the Microsoft Visual C++ x64 Redistributable. The v0.1.2 installer is unsigned. You can verify its SHA-256 checksum on the [release page](https://github.com/ikenainanodesu/SoapLockASIO/releases/tag/v0.1.2).

<details>
<summary>Upgrade or uninstall</summary>

- **Upgrading from an earlier MSI** — Run the new installer directly. It preserves your NTP settings.
- **Migrating from the old PowerShell installer** — Run the old `setup.ps1 -Uninstall` before installing the MSI.
- **Uninstalling the MSI** — Open **Settings → Apps → Installed apps** in Windows and uninstall **Soap Lock ASIO**. This keeps your NTP server address. Do not use the old removal script for an MSI installation.

The installer places the DLL in `%ProgramFiles%\Soap Lock ASIO` and registers the 64-bit ASIO device and COM class. You can skip `regsvr32`.

</details>

## Clock and routing options

| Use case | Setup |
| --- | --- |
| Local clock | Clear **NTP SERVER**, click **APPLY**, and keep the host’s audio stream running. |
| Shared time reference | Use the same trusted NTP server, sample rate, and buffer size on each computer. For the best initial alignment, wait for the first successful sync before starting the streams. |
| Stereo loopback | Audio sent to `Send L/R` appears on `Return L/R` in the next buffer of the same driver instance. To avoid feedback, keep Return from feeding directly back into its own Send. |

Supported buffer sizes are **64, 128, 256, 512, 1024, and 2048 frames**. If late blocks keep accumulating, try increasing the buffer size from 256 to 512 frames and watch the chart on the right.

<details>
<summary>NTP server addresses and saved settings</summary>

Enter a hostname, IPv4 address, or IPv6 address without a protocol prefix. The default port is UDP 123. Replace the examples below with your own server address.

| Address type | Default port | Custom port |
| --- | --- | --- |
| Hostname | `time.example.org` | `time.example.org:8123` |
| IPv4 | `192.0.2.10` | `192.0.2.10:8123` |
| IPv6 | `2001:db8::1` | `[2001:db8::1]:8123` |

**APPLY** saves changes and applies them immediately. **OK** saves and closes the panel. **CANCEL** discards only unapplied edits. The driver stores the address in `%LOCALAPPDATA%\SoapLock\ntp.txt`. Reload other open driver instances to pick up the change.

</details>

## Reading the control panel

Drag the dark title bar to move the panel. Click `[ X ]` or press **Esc** or **Alt+F4** to close it. As with **CANCEL**, any changes you already applied stay in effect.

The brackets around **NTP SERVER** turn bright green when the field has focus. Type or paste the address after the `>` prompt. Only the address is saved.

The panel refreshes once a second. The driver normally polls the NTP server every **64 seconds**. Check the upper-left status for the clock source and the chart on the right for recent scheduling delays.

| Status | What it means |
| --- | --- |
| `[~] LOCAL CLOCK` | The driver uses the local monotonic clock because no server is configured. |
| `[?] WAITING FOR NTP` | The driver has requested its first valid sample. |
| `[*] NTP SYNCHRONIZED` | The driver has received a valid sample. **Last reply** shows how long ago the server responded. |
| `[!] LOCAL CLOCK` | The driver has yet to receive a valid reply. Use the error message to check DNS, the UDP port, and server availability. |
| `[!] HOLDOVER` | The most recent request failed. The driver keeps the previous frequency estimate and displays the last valid readings. Error can grow over time while the server is unreachable. |

**Left chart · RAW OFFSET** — Each `*` marks the raw offset from a valid reply. The chart shows up to eight samples, oldest to newest. **OFFSET** is the model’s estimate at the latest sample, and **RTT** is the last round-trip time. **DRIFT** shows `—` until the driver has at least two qualifying samples spaced far enough apart.

**Right chart · NEW LATE BLOCKS** — Each column represents one of the last 30 panel updates. An underscore `_` means zero new late blocks. The height of each `#` bar scales to the peak in the visible window. Blank columns have no observations yet. **LATE BLOCKS** counts all scheduling periods missed by this driver instance.

> [!IMPORTANT]
> **OFFSET** includes the difference between the server and the computer’s local time when the driver instance started. It cannot tell you how far apart two computers’ audio outputs are. The driver leaves the Windows system clock unchanged.

<details>
<summary>Clock algorithm, limitations, and two-computer measurements</summary>

- A background thread uses the four-timestamp NTPv4 unicast exchange described in [RFC 5905](https://www.rfc-editor.org/rfc/rfc5905). It checks the response mode, version, request match, leap indicator, stratum, and round-trip time. A Kiss-o’-Death response extends the polling interval. The client uses one server without authentication. Choose a trusted server on the same wired LAN.
- The driver selects low-latency samples from the last eight replies and uses linear regression to estimate frequency error, limited to ±200 ppm. On first sync, the scheduler selects the nearest buffer boundary. It then applies corrections continuously, limiting total rate adjustment to ±300 ppm.
- The audio thread uses a high-resolution waitable timer and the MMCSS Pro Audio task, with a fallback to ordinary thread waits. It performs no DNS lookups, network requests, or file I/O. ASIO timestamps use the local performance counter (QPC) in nanoseconds. Sample position starts at zero each time the stream starts. The scheduler skips expired periods to avoid bursts of callbacks.
- The driver aligns buffer periods and phase within each buffer. It cannot detect a timeline difference of a whole number of buffers. It does not provide simultaneous starts across computers, network audio transport, cross-process sharing, hardware clock control, resampling, or WDM/WASAPI endpoints.

**Measuring drift between two computers** — Asymmetric network paths, system scheduling, and host behavior all affect accuracy. At 48 kHz, a target of 5 ms over eight hours corresponds to 240 frames. Interpolate timestamps against an independent shared reference or record a common pulse on both machines. Subtract the initial sample offset, then record the maximum deviation, missed periods, recovery time after a network outage, and CPU load. Comparing 256-frame callback counts alone cannot verify a 240-frame limit. The driver offers no guarantee of sample-accurate sync or a fixed drift bound.

</details>

## Build from source

Install [stable Rust for MSVC x64](https://rust-lang.org/install), the Visual Studio **Desktop development with C++** workload with x64 MSVC and the Windows SDK, and 64-bit Python 3.10 or later. Run the following command in 64-bit PowerShell from the repository root.

```powershell
.\scripts\build.ps1
```

The script runs Rust unit tests offline and builds the release DLL. A Python host tests stereo loopback, double-buffer recreation, sample position, and both ASIO callback modes. MakeCab and Windows Installer then package `dist\SoapLockASIO-0.1.2-x64.msi`. The script checks the installation plan and retests the DLL extracted from the MSI. By default, it uses temporary settings, leaves the driver unregistered, and makes no requests to external time servers.

The [Windows workflow](https://github.com/ikenainanodesu/SoapLockASIO/actions/workflows/windows.yml) installs, tests, and removes the MSI on a disposable runner, then uploads the build artifacts on success.

<details>
<summary>Preview the panel and run integration tests</summary>

These commands require a Windows desktop. None of them installs the driver.

```powershell
# Preview with your own settings. Applying a server address sends an NTP request.
python.exe .\tests\host.py .\dist\soap_lock_asio.dll --panel

# Test the panel, invalid replies, and local fallback with a temporary loopback server.
python.exe .\tests\panel.py .\dist\soap_lock_asio.dll

# Extract the DLL from the MSI and run the host and panel tests.
python.exe .\tests\installer.py --panel
```

You can also run `.\scripts\build.ps1 -Panel` to open the panel during the build. Automated panel tests use an ephemeral local UDP port and leave port 123 free. The eight-hour Rust simulation assumes a constant 55 ppm frequency error, ideal 64-second polling, and jitter-free timestamps. Measure drift on real hardware to assess your setup.

</details>

## License and credits

The original code and documentation are available under the [MIT License](LICENSE). The DLL includes the license and [third-party notices](THIRD_PARTY_NOTICES.txt), including those for the Rust runtime.

**Panel typeface**　[Maple Mono v8.1](https://github.com/subframe7536/maple-font/releases/tag/v8.1) · TTF AutoHint Regular / Bold · Copyright 2022 The Maple Mono Project Authors. The DLL loads the embedded fonts at runtime. They require no system-wide installation and are distributed under the [SIL Open Font License 1.1](assets/maple-mono/LICENSE.txt).

ASIO is a registered trademark of Steinberg Media Technologies GmbH. This independent project does not include the [Steinberg ASIO SDK](https://www.steinberg.net/developers/).
