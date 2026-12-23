param(
    [int]$Seconds = 15
)

$ErrorActionPreference = 'Stop'

if (-not ('NaptopAudioProbe' -as [type])) {
    Add-Type -Language CSharp -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

public static class NaptopAudioProbe {
    [ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")]
    private class MMDeviceEnumeratorComObject {}

    [Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IMMDeviceEnumerator {
        int EnumAudioEndpoints(int dataFlow, int dwStateMask, out IMMDeviceCollection ppDevices);
        int GetDefaultAudioEndpoint(int dataFlow, int role, out IMMDevice ppEndpoint);
    }

    [Guid("0BD7A1BE-7A1A-44DB-8397-CC5392387B5E"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IMMDeviceCollection {
        int GetCount(out int pcDevices);
        int Item(int nDevice, out IMMDevice ppDevice);
    }

    [Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IMMDevice {
        int Activate(ref Guid iid, int dwClsCtx, IntPtr pActivationParams, [MarshalAs(UnmanagedType.IUnknown)] out object ppInterface);
    }

    [Guid("77AA99A0-1BD6-484F-8BC7-2C654C9A9B6F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IAudioSessionManager2 {
        int GetAudioSessionControl(IntPtr AudioSessionGuid, int StreamFlags, out IntPtr SessionControl);
        int GetSimpleAudioVolume(IntPtr AudioSessionGuid, int StreamFlags, out IntPtr AudioVolume);
        int GetSessionEnumerator(out IAudioSessionEnumerator SessionEnum);
    }

    [Guid("E2F5BB11-0570-40CA-ACDD-3AA01277DEE8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IAudioSessionEnumerator {
        int GetCount(out int SessionCount);
        int GetSession(int SessionCount, out IAudioSessionControl Session);
    }

    [Guid("F4B1A599-7266-4319-A8CA-E70ACB11E8CD"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IAudioSessionControl {
        int GetState(out int pRetVal);
    }

    [Guid("BFB7FF88-7239-4FC9-8FA2-07C950BE9C6D"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IAudioSessionControl2 {
        int GetState(out int pRetVal);
        int GetDisplayName([MarshalAs(UnmanagedType.LPWStr)] out string pRetVal);
        int SetDisplayName([MarshalAs(UnmanagedType.LPWStr)] string Value, ref Guid EventContext);
        int GetIconPath([MarshalAs(UnmanagedType.LPWStr)] out string pRetVal);
        int SetIconPath([MarshalAs(UnmanagedType.LPWStr)] string Value, ref Guid EventContext);
        int GetGroupingParam(out Guid pRetVal);
        int SetGroupingParam(ref Guid Override, ref Guid EventContext);
        int RegisterAudioSessionNotification(IntPtr NewNotifications);
        int UnregisterAudioSessionNotification(IntPtr NewNotifications);
        int GetSessionIdentifier([MarshalAs(UnmanagedType.LPWStr)] out string pRetVal);
        int GetSessionInstanceIdentifier([MarshalAs(UnmanagedType.LPWStr)] out string pRetVal);
        int GetProcessId(out uint pRetVal);
    }

    public static Dictionary<uint, int> GetAudioSessions() {
        var pids = new Dictionary<uint, int>();
        var enumerator = (IMMDeviceEnumerator)new MMDeviceEnumeratorComObject();
        IMMDeviceCollection devices;
        // eRender = 0, DEVICE_STATE_ACTIVE = 1
        if (enumerator.EnumAudioEndpoints(0, 1, out devices) != 0 || devices == null) {
            return pids;
        }
        int devCount;
        devices.GetCount(out devCount);
        Guid iidManager2 = typeof(IAudioSessionManager2).GUID;
        for (int d = 0; d < devCount; d++) {
            IMMDevice device;
            if (devices.Item(d, out device) != 0 || device == null) continue;
            object mgrObj;
            if (device.Activate(ref iidManager2, 23, IntPtr.Zero, out mgrObj) != 0 || mgrObj == null) continue;
            var mgr = (IAudioSessionManager2)mgrObj;
            IAudioSessionEnumerator sessionEnum;
            if (mgr.GetSessionEnumerator(out sessionEnum) != 0 || sessionEnum == null) continue;
            int count;
            sessionEnum.GetCount(out count);
            for (int i = 0; i < count; i++) {
                IAudioSessionControl ctrl;
                if (sessionEnum.GetSession(i, out ctrl) != 0 || ctrl == null) continue;
                var ctrl2 = ctrl as IAudioSessionControl2;
                if (ctrl2 == null) continue;
                int state;
                uint pid;
                // AudioSessionStateInactive = 0, AudioSessionStateActive = 1, AudioSessionStateExpired = 2
                if (ctrl2.GetState(out state) == 0 && ctrl2.GetProcessId(out pid) == 0 && state != 2) {
                    int existing;
                    if (!pids.TryGetValue(pid, out existing) || state == 1) {
                        pids[pid] = state;
                    }
                }
            }
        }
        return pids;
    }
}
"@
}

function Get-Role {
    param([int]$ProcessId)
    $wmi = Get-CimInstance Win32_Process -Filter "ProcessId = $ProcessId" -ErrorAction SilentlyContinue
    if ($wmi -and $wmi.Name -ne 'naptop.exe') { return 'browser' }
    $cmd = if ($wmi) { [string]$wmi.CommandLine } else { '' }
    if ($cmd -match '--background') { return 'background' }
    if ($cmd -match '--scene') { return 'scene' }
    return 'settings'
}

# Naptop and all that it started: a process for each effect wallpaper, and the browser of web pages.
function Get-Family {
    $all = @(Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name)
    $ids = @($all | Where-Object { $_.Name -eq 'naptop.exe' } | ForEach-Object { [int]$_.ProcessId })
    for ($i = 0; $i -lt $ids.Count; $i++) {
        $ids += @($all | Where-Object { $_.ParentProcessId -eq $ids[$i] -and $ids -notcontains $_.ProcessId } |
            ForEach-Object { [int]$_.ProcessId })
    }
    if ($ids.Count) { Get-Process -Id $ids -ErrorAction SilentlyContinue }
}

function Get-GpuEngineUsage {
    param([int[]]$Pids)
    $result = @{}
    foreach ($p in $Pids) { $result[$p] = 0.0 }
    try {
        $samples = (Get-Counter '\GPU Engine(*)\Utilization Percentage' -ErrorAction Stop).CounterSamples
        foreach ($s in $samples) {
            if ($s.InstanceName -match '^pid_(\d+)_') {
                $pidNum = [int]$matches[1]
                if ($result.ContainsKey($pidNum)) {
                    $result[$pidNum] += [double]$s.CookedValue
                }
            }
        }
    } catch {
        # GPU counters may be unavailable in some environments.
    }
    return $result
}

function Get-GpuDedicatedMb {
    param([int[]]$Pids)
    $result = @{}
    foreach ($p in $Pids) { $result[$p] = 0.0 }
    try {
        $samples = (Get-Counter '\GPU Process Memory(*)\Dedicated Usage' -ErrorAction Stop).CounterSamples
        foreach ($s in $samples) {
            if ($s.InstanceName -match '^pid_(\d+)_') {
                $pidNum = [int]$matches[1]
                if ($result.ContainsKey($pidNum)) {
                    $result[$pidNum] += ([double]$s.CookedValue / 1MB)
                }
            }
        }
    } catch {
        # GPU counters may be unavailable in some environments.
    }
    return $result
}

$procsStart = @(Get-Family)
if ($procsStart.Count -eq 0) {
    Write-Output 'No naptop process running.'
    exit 0
}

$startCpu = @{}
foreach ($p in $procsStart) {
    $startCpu[$p.Id] = $p.TotalProcessorTime.TotalSeconds
}

$pidList = @($procsStart | ForEach-Object { $_.Id })
$gpuSum = @{}
foreach ($id in $pidList) { $gpuSum[$id] = 0.0 }
$gpuSamples = 0

$sw = [System.Diagnostics.Stopwatch]::StartNew()
if ($Seconds -le 0) { $Seconds = 1 }
while ($sw.Elapsed.TotalSeconds -lt $Seconds) {
    $sample = Get-GpuEngineUsage -Pids $pidList
    foreach ($id in $pidList) { $gpuSum[$id] += $sample[$id] }
    $gpuSamples++
    $remainingMs = [int](($Seconds - $sw.Elapsed.TotalSeconds) * 1000)
    if ($remainingMs -gt 0) {
        Start-Sleep -Milliseconds ([Math]::Min(1000, $remainingMs))
    }
}
$elapsed = [Math]::Max(0.1, $sw.Elapsed.TotalSeconds)

$procsEnd = @(Get-Family)
$audioSessions = [NaptopAudioProbe]::GetAudioSessions()
$gpuMem = Get-GpuDedicatedMb -Pids @($procsEnd | ForEach-Object { $_.Id })
$perfProcs = @{}
foreach ($row in (Get-CimInstance Win32_PerfRawData_PerfProc_Process -Property IDProcess, WorkingSetPrivate -ErrorAction SilentlyContinue)) {
    $perfProcs[[int]$row.IDProcess] = $row
}

$logicalCpus = [Environment]::ProcessorCount
$total = @(0.0) * 5

foreach ($p in $procsEnd) {
    $role = Get-Role -ProcessId $p.Id
    $cpu0 = if ($startCpu.ContainsKey($p.Id)) { $startCpu[$p.Id] } else { $p.TotalProcessorTime.TotalSeconds }
    $cpuDelta = [Math]::Max(0.0, $p.TotalProcessorTime.TotalSeconds - $cpu0)
    $cpuPct = ($cpuDelta / ($elapsed * $logicalCpus)) * 100.0

    $ramMb = if ($perfProcs.ContainsKey($p.Id)) {
        [double]$perfProcs[$p.Id].WorkingSetPrivate / 1MB
    } else {
        [double]$p.WorkingSet64 / 1MB
    }
    $commitMb = [double]$p.PrivateMemorySize64 / 1MB
    $gpuPct = if ($gpuSamples -gt 0 -and $gpuSum.ContainsKey($p.Id)) { $gpuSum[$p.Id] / $gpuSamples } else { 0.0 }
    $gpuMb = if ($gpuMem.ContainsKey($p.Id)) { $gpuMem[$p.Id] } else { 0.0 }

    $hasAudioSession = $audioSessions.ContainsKey([uint32]$p.Id)
    $audioState = if ($hasAudioSession) { $audioSessions[[uint32]$p.Id] } else { -1 }
    $audioSesLoaded = $false
    try {
        foreach ($m in $p.Modules) {
            if ($m.ModuleName -ieq 'AudioSes.dll') {
                $audioSesLoaded = $true
                break
            }
        }
    } catch {}
    $audioLabel = if ($audioState -eq 1) { 'active' } elseif ($audioState -eq 0) { 'inactive' } elseif ($audioSesLoaded) { 'no(dll)' } else { 'no' }

    $tcpCount = @(Get-NetTCPConnection -OwningProcess $p.Id -ErrorAction SilentlyContinue).Count
    $udpCount = @(Get-NetUDPEndpoint -OwningProcess $p.Id -ErrorAction SilentlyContinue).Count
    $netCount = $tcpCount + $udpCount

    Write-Output ("role={0} pid={1} CPU%={2:F2} RAM_MB={3:F1} Commit_MB={4:F1} GPU%={5:F2} GPU_MB={6:F1} Audio={7} Net={8}" -f $role, $p.Id, $cpuPct, $ramMb, $commitMb, $gpuPct, $gpuMb, $audioLabel, $netCount)
    $n = 0
    foreach ($x in $cpuPct, $ramMb, $commitMb, $gpuPct, $gpuMb) { $total[$n++] += $x }
}
Write-Output ("all CPU%={0:F2} RAM_MB={1:F1} Commit_MB={2:F1} GPU%={3:F2} GPU_MB={4:F1}" -f $total)
