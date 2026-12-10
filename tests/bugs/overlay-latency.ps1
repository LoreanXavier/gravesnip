# VISIBLE DESKTOP: sends synthetic mouse and keyboard input. Run it only when
# the user agreed to give up the screen.
# Hotkey -> overlay window shown (visible and uncloaked), both apps in their
# as-found state (quick markup ON), measured the same way for both targets
# with the probes of tests/harness/Snip.ps1:
#   series a: activate, overlay, 500 ms, Esc (select-phase cancel)
#   series b: activate, overlay, 700 ms, 600x400 drag so mouse-up enters
#             markup, 1500 ms, Esc, overlay must close (markup-phase cancel)
# Apps are interleaved in blocks (ABAB, the app that goes first alternates).
# Every block starts after -IdleSec of idle; its first sample is labelled
# 'cold', the rest 'warm'. Each sample records the overlay's PID and whether
# that PID existed before the launch, so a process spawn can be told apart
# from a reused process. One JSON line per sample goes to -OutFile.
param([string[]]$Series = @('a', 'b'), [int]$BlocksPerApp = 4, [int]$WarmPerBlock = 5,
      [int]$IdleSec = 60, [string]$Exe, [string]$OutFile, [switch]$CheckOnly)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\..\harness\Snip.ps1"
$prefix = @{ ours = (Get-TargetPrefix 'ours' $Exe); original = (Get-TargetPrefix 'original') }
Initialize-Probes $prefix.ours; Initialize-Probes $prefix.original

function Write-Rec($rec) {
  $j = (New-Object PSObject -Property $rec) | ConvertTo-Json -Compress -Depth 4
  if ($OutFile) { [IO.File]::AppendAllText($OutFile, $j + "`n") }
  $j
}

function Invoke-OverlaySample([string]$Target, [string]$S, [string]$Block, [int]$I, [string]$Kind, [int]$R) {
  $p = $prefix[$Target]
  [Probe]::Forget()
  $rec = [ordered]@{ series = $S; target = $Target; block = $Block; i = $I; kind = $Kind; r = $R; at = (Get-Date).ToString('o'); status = '' }
  $pre = [Probe]::CountOverlays($p)
  if ($pre -gt 0) { $null = Send-EscToTarget $p; Start-Sleep -Milliseconds 500; [Probe]::Forget(); $pre = [Probe]::CountOverlays($p) }
  $rec.overlays_before = $pre; $rec.cloaked_before = [Probe]::lastCloaked
  if ($pre -gt 0) { $rec.status = 'stale_overlay'; return $rec }
  $before = @(Get-TargetProcs $p | ForEach-Object { $_.Id })
  $rec.pids_before = $before
  $sw = [Diagnostics.Stopwatch]::StartNew()
  Start-Target $Target
  $rec.launch_call_ms = $sw.Elapsed.TotalMilliseconds
  $t = [Probe]::WaitOverlay($p, $sw, 5000)
  $rec.overlay_shown_ms = $t
  $rec.overlay_window_visible_any_ms = [Probe]::lastAnyMs
  $rec.overlay_class = [Probe]::lastCls; $rec.overlay_pid = [Probe]::lastPid
  $rec.overlay_exe = [IO.Path]::GetFileName([Probe]::PathOf([Probe]::lastPid))
  $rec.overlay_pid_existed_before = ($before -contains [Probe]::lastPid)
  if ($t -lt 0) { $rec.status = 'no_overlay'; $rec.pids_after = @(Get-TargetProcs $p | ForEach-Object { $_.Id }); return $rec }
  if ($S -eq 'a') {
    Start-Sleep -Milliseconds 500
  } else {
    Start-Sleep -Milliseconds 700
    $x0 = 200 + 10 * $R; $y0 = 200
    [H]::Down($x0, $y0); Start-Sleep -Milliseconds 40; [H]::Move($x0 + 300, $y0 + 200); Start-Sleep -Milliseconds 40
    [H]::Move($x0 + 600, $y0 + 400); Start-Sleep -Milliseconds 40
    $seq = [H]::ClipSeq()
    [H]::UpNow($x0 + 600, $y0 + 400)
    Start-Sleep -Milliseconds 1500
    # Quick markup ON: mouse-up enters markup on the overlay, nothing is copied.
    $rec.clipboard_changed_after_mouseup = ([H]::ClipSeq() -ne $seq)
    [Probe]::Forget(); $rec.overlays_in_markup = [Probe]::CountOverlays($p)
  }
  $rec.esc_sent = Send-EscToTarget $p
  $sw2 = [Diagnostics.Stopwatch]::StartNew()
  $closed = [Probe]::WaitNoOverlay($p, $sw2, 3000)
  if ($closed -lt 0) {
    # One more guarded Esc (e.g. a prompt took the first one); logged.
    $rec.esc2_sent = Send-EscToTarget $p
    $closed = [Probe]::WaitNoOverlay($p, $sw2, 6000)
  }
  $rec.overlay_closed_ms = $closed
  Start-Sleep -Milliseconds 300
  $rec.pids_after = @(Get-TargetProcs $p | ForEach-Object { $_.Id })
  $rec.overlay_pid_alive_after = ($rec.pids_after -contains $rec.overlay_pid)
  $rec.status = if ($closed -lt 0) { 'overlay_not_closed' } elseif ($S -eq 'b' -and $rec.overlays_in_markup -lt 1) { 'no_markup_overlay' } else { 'ok' }
  return $rec
}

$script:lastActivity = Get-Date   # the first block waits a full idle period too
function Wait-Idle {
  $left = $IdleSec - ((Get-Date) - $script:lastActivity).TotalSeconds
  if ($left -gt 0) { Start-Sleep -Milliseconds ([int]($left * 1000)) }
}

if ($CheckOnly) {
  # One markup-phase sample of each app to confirm the quick markup state.
  foreach ($tg in 'original', 'ours') { Write-Rec (Invoke-OverlaySample $tg 'b' 'check' 0 'check' 0); Start-Sleep -Seconds 2 }
  return
}

foreach ($S in $Series) {
  $r = 0
  for ($round = 0; $round -lt $BlocksPerApp; $round++) {
    $order = if ($round % 2 -eq 0) { @('ours', 'original') } else { @('original', 'ours') }
    foreach ($tg in $order) {
      Wait-Idle
      $blk = "$S$($round + 1)"
      for ($i = 0; $i -le $WarmPerBlock; $i++) {
        $kind = if ($i -eq 0) { 'cold' } else { 'warm' }
        $idle = [math]::Round(((Get-Date) - $script:lastActivity).TotalSeconds, 1)
        $rec = Invoke-OverlaySample $tg $S $blk $i $kind ($r + $i)
        $rec.idle_before_s = $idle
        Write-Rec $rec
        $script:lastActivity = Get-Date
        Start-Sleep -Milliseconds 700
      }
    }
    $r += $WarmPerBlock + 1
  }
}
