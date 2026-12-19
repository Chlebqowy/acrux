# Acrux AI 1.0 stress and failure report

## Release decision · 19 December 2026

**NO-GO for 1.0.** The fixes passed their targeted checks on `5bc6ba6f7da637b5f8f966e50bc075be47c94c1f`, version `1.0.0-pre`. No open confirmed P0 or P1 was reproduced on that candidate. There was no unexplained Acrux crash or evidence of corruption of previously saved bytes in the completed checks. The remaining release risks include incomplete remote and native recovery coverage, timing variability and incomplete attribution of process memory. The last two hours on ARM macOS ended with stable RSS, but a headless demo cannot settle the behavior of a working desktop with real terminals and editor saves.

### Release gates and next steps

1. **Keep the data-loss and failure-recovery gates open.** Run guest-to-guest PC-link disconnects during write, stale-version retry, interrupted transfer and session disappearance. Verify both endpoints' hashes and exactly-once behavior. Run the remaining save and recovery matrix in the historical coverage section. Local HTTP fixture results do not certify PC-link behavior.
2. **Verify performance with matched measurements.** Compare live Mac allocations at matching phases before classifying growth as a leak. Repeat on native hardware with stable load and interactive frame timing. Verify keyboard and pointer access to the lower sidebar at the minimum size.
3. **Complete platform coverage.** Windows x64 and ARM64 installer checks passed. The separate QEMU desktop remained inaccessible. The user libvirt registry was empty and a time-limited system query did not return. Mac checks ran on GitHub runners and the GPU measurements on Linux were offscreen. No VM result establishes native GPU performance or desktop parity. The two-hour workload was the agreed revision to the original duration. A combined two-hour interactive run with PTYs, file saves and fault injection remains open.

The dated sections below retain the original findings, failed attempts, coverage gaps and reproduction details. The latest outcomes here supersede older statuses. The builds also include intervening repository changes, including `d3dd8cb` and `40a6012` between the last two candidates. The comparisons cannot isolate the effect of one patch on frame time.

### Test suite and builds

| Revision | Linux workspace | macOS ARM64 / Intel | Packaging |
|---|---:|---:|---|
| `bc073f2` | [533 passed](https://github.com/Chlebqowy/acrux/actions/runs/50427610735) | [531 / 531 passed](https://github.com/Chlebqowy/acrux/actions/runs/50427607941) | 6 passed |
| `5bc6ba6` | [540 passed](https://github.com/Chlebqowy/acrux/actions/runs/50429770733) | [538 / 538 passed](https://github.com/Chlebqowy/acrux/actions/runs/50429768106) | 6 passed |

Each included ignored tests, with zero failed or ignored. Example targets compiled with zero example tests. Clippy passed with warnings denied. The final source export also passed 540 tests locally in an isolated offline environment. The first local lint wrapper could not select a rustup toolchain under the empty HOME. Direct invocation of `/usr/bin/cargo-clippy clippy --locked --offline --workspace --all-targets -- -D warnings` passed. A prior local profile driver exited 143 and was rerun from the start. Only completed samples are reported. All six Linux, Windows and macOS x86-64 and ARM64 packaging jobs passed on each revision. Publishing was skipped. No tags were changed.

**Branch scope.** During the idle test the branch advanced to `4c079c60b1248f7ab8ee646d17f63c1ac24d00d5`, changing first-turn prompt configuration and linked preferences. A separate Linux source export passed 541 tests with zero failures or ignored tests, example targets and Clippy. See `resolved/branch`. The two-hour, package, graphical and VM tests apply to the earlier commit. Retest the changed prompt and link paths before signing off on the newer revision.

### Two-hour macOS endurance

The two new ARM jobs used the same continuous release demo as the previous pair below. macOS 15.8.3, Apple silicon, three CPUs, 7 GiB. Sampling excluded only the transient startup row. Each produced 241 process samples, five threads, 13 descriptors, zero direct children and empty stderr. Frame summaries cover complete five-second windows. The headless loop actively drives frames and does not measure OS-driven repaint frequency or GPU utilization.

| ARM metric | `bc073f2` | `5bc6ba6` |
|---|---:|---:|
| Frames | 41,163 | 41,459 |
| Full / no effects streaming UI p95 | 1.08 / 0.48 ms | 3.02 / 0.77 ms |
| Median active p95 at 10 / 25 / 50 tabs | 12.48 / 12.28 / 12.26 ms | 12.35 / 11.81 / 12.36 ms |
| Worst step | 77.13 ms | 50.70 ms |
| Median recovery p95 | 4.10 ms | 4.10 ms |
| CPU median / maximum | 3.9% / 10.6% | 3.5% / 11.3% |
| First post-start → last RSS | 47.34 → 59.91 MiB | 47.38 → 63.41 MiB |
| Net increase | 12.56 MiB | 16.03 MiB |

```mermaid
xychart-beta
    title "ARM RSS in MiB, bc073f2 then 5bc6ba6, 20-sample medians"
    x-axis "Approximate minutes" [10,20,30,40,50,60,70,80,90,100,110,120]
    y-axis "MiB" 45 --> 75
    line [53.9,55.9,56.8,57.3,57.3,57.3,57.4,57.5,57.9,58.7,59.1,59.9]
    line [53.7,56.3,57.5,58.8,60.1,61.7,62.6,63.1,63.3,63.4,63.4,63.4]
```

**P2 investigation, reduced concern.** The final 25 samples on `5bc6ba6` were identical at 64,928 KiB for 724 seconds, including recovery. Both two-hour series were nondecreasing. Earlier runs grew 21.94 and 23.33 MiB. Allocator or framework caching is plausible. There is no Mac live-object trace establishing a remaining leak or proving the reason for the plateau. Intel's three-minute control on the latest build completed 1,309 frames, peaked at 73.02 ms, and recorded 3.43 ms full-effects streaming UI p95 versus 4.17 ms on `bc073f2`. No Mac stderr. Intel variation across runs remains unresolved.

### Linux release profiles

| Offscreen measurements | `bc073f2` | `5bc6ba6` | `5bc6ba6` repeat with idle guest |
|---|---:|---:|---:|
| Streaming UI p95 full / none, ms | 3.31 / 1.20 | 3.12 / 1.49 | 2.70 / 1.48 |
| Tessellation p95 full / none, ms | 0.66 / 0.52 | 0.88 / 0.64 | 0.63 / 0.64 |
| Heavy conversation / 500-line editor UI p95, ms | 4.20 / 1.46 | 7.51 / 1.86 | 5.38 / 1.73 |
| Warm llvmpipe median, ms, two runs | 40.34 / 49.93 | 51.67 / 51.91 | 40.54 / 39.32 |
| NVIDIA RTX 5070 median, ms, two runs | 13.50 / 14.02 | 14.06 / 15.22 | 14.15 / 15.08 |

The latest streaming fill estimate was 6.18 screen areas with full effects and 2.52 without. With the normal allocator the last Linux samples after 180 seconds plus recovery were 49.8 and 51.4 MiB RSS, five threads and nine descriptors. The small screenshots on Linux and both Mac architectures retain the composer but clip lower sidebar content. The Linux 720×480 diagnostic again flagged a code-label overflow. See the visual evidence in the illustrated report. No layout or control changes were made.

### Matched Linux comparison after guest shutdown

Four rounds used identical profiler source and lockfile, release flags and host. Each round ran both commits, reversing the order every round. The Vulkan loader confirmed the driver for every render. Results are medians of four per-run statistics, in milliseconds. Each render statistic covers ten samples including readback. The editor and heavy UI timings measure CPU work in the respective profile invocation.

| Statistic | `7df3943` | `5bc6ba6` |
|---|---:|---:|
| Streaming UI p95, full | 2.385 | 2.460 |
| Streaming UI p95, none | 1.265 | 1.220 |
| Tessellation p95, full | 0.590 | 0.585 |
| Heavy conversation UI p95, software run | 4.975 | 4.775 |
| 500-line editor UI p95, software run | 1.065 | 1.280 |
| 500-line editor UI p95, NVIDIA run | 1.255 | 1.280 |
| llvmpipe full render p50 | 40.160 | 40.660 |
| RTX 5070 full render p50 | 13.875 | 14.410 |

**P2 suspected performance issue, low confidence.** Editor p95 rose 20% in the software series, with overlapping 1.03–1.87 ms and 1.05–1.48 ms ranges. In the NVIDIA series the difference was 2%. Editor p50 changed from 0.90 to 0.93 ms and from 0.875 to 0.89 ms respectively. The earlier large heavy-conversation difference did not persist. Timing variability and short sampling are plausible contributors. No code cause was isolated. Before changing the editor, reproduce on a quiet host with more samples and collect per-frame layout costs. Retain the paired profile as a regression check. See `examples/profile.rs` and `resolved/paired/{metrics,editor}.txt`.

To replay, use source exports at the two revisions. Build the profiler in each with the flags below, copy the resulting executables to `$D/pair/7df3943` and `$D/pair/5bc6ba6`, then run `bash "$D/resolved/paired/run.sh"`. Its SHA-256 check is for the original executables. For a fresh build, preserve the original manifest and record the rebuilt hashes in a working copy using `(cd "$D/pair" && sha256sum 5bc6ba6 7df3943 > "$D/resolved/paired/SHA256SUMS")`.

### Final guest retest

An isolated copy of the existing powered-off `orbit-linux` definition ran under VirtualBox 7.2.22, UUID `b4462ac1-c2ac-4959-941b-ff622507b66c`. Snapshot `97b76336-8e50-4f90-bec4-cf23d6f23846` preceded boot. Debian 13.8, kernel 6.12.118+deb13-cloud-amd64, 2 vCPUs, 2 GiB, VMSVGA, Xvfb 1440×900, software Vulkan. Disposable profiles, systemd private networking, 1,100 MiB memory and 160 tasks per service. The candidate's x86-64 Debian package SHA-256 was `d4088b7740c71dbce98c6a22a2a01f0810572d07df50140e1e17a7e54d8d300b` on both sides. Extracted executable SHA-256 was `05b3cf137cd2feb8fd2f29955ddf064e8859b91756c4b30dac97339e119289b7`.

The first expanded run stopped during an interruption of the testing environment. VirtualBox was found powered off with no normal shutdown record in that log. The cause is unresolved. The last agent transcript had a zero-filled tail. The guest rebooted from the same disposable disk, package and executable hashes still matched, and partial evidence was saved as `resolved/guest/interrupted`. No evidence attributes the VM shutdown to Acrux. The full expanded rerun finished in 455 seconds with a 493.5 MiB service peak, empty driver stderr and no unexpected panic in application logs. Only the completed rerun counts for that sequence.

| Check on `5bc6ba6` | Result and evidence under `resolved/guest/` |
|---|---|
| Fresh demo and startup guards | Initial application window mapped at 400 ms on a fresh profile. OS disk cache was not flushed. Limits 14, 16 and 18 exited 1 with descriptor guidance, 24 opened, and all four unrestricted retries exited 0. Both 1 MiB single-line starts exited 0 with 163.0 and 165.5 MiB settled RSS, all original hashes preserved. Short-row control displayed normally. Same guard outcomes on `bc073f2`. See `baseline.jsonl`, `fd*.jsonl`, `long.jsonl` and `short.jsonl`. |
| Configuration, graphics and UI | `expanded/cases.jsonl` covers missing agent PATH, malformed, mistyped, stale and read-only preferences, idle and terminal SIGKILL followed by restart, resizing, shortcuts, unmap/remap, descriptor and CPU restrictions. Forced Vulkan with a nonexistent driver exited 1 with a WGPU surface error, no window. Automatic selection opened and exited 0 in `expanded/fault.jsonl`. |
| Editor and file manager | `expanded/saved.jsonl` hashes matched expected edits for text, empty, 1 MiB, mixed endings and symlink after typing, undo, redo and two saves. The 10, 50 and 100 MiB and binary fixtures were open-only and retained the original hashes. These results do not prove full edit support at those sizes. Directories with 1,000 and 10,000 Unicode names opened. The read-only fixture remained unchanged. |
| Save failures and restart | `expanded/fault.jsonl` preserved external bytes `newer`, the moved file's original hash and the absence of the deleted path. A private 2 MiB tmpfs reached zero remaining blocks. The editor displayed ENOSPC and the original SHA-256 survived restart. The driver deliberately killed after recording each of these four cases. All restarted and exited 0. |
| Staged writes | `expanded/interrupt.jsonl` recorded temporary-file changes before deliberate SIGKILL in editor save, preferences save and shutdown. On all three restarts, preferences parsed, the saved editor hash remained `91b6ff2eb97abc19525bb8d4692654a037e00ab246f0b3c290ad8b085ac86f1b` and exit was 0. The uncommitted append was lost. Staging files of 1,048,581, 1,265 and 1,107 bytes respectively remained on disk. |
| Terminal cleanup | Sets of 1, 5, 10 and 20 shells, output of 20,000 lines and a bounded sleep on the active shell, ten resizes per set. No tracked direct shell PID remained after exit. This is a point check with only one busy shell per set. See `expanded/saved.jsonl`. |
| Conversations | `expanded/agents.txt` recorded RSS of 173.2, 200.1 and 365.2 MiB for 100, 1,000 and 10,000 messages. The final result 4,999 is visible in `expanded/10000latest.png`. The 250-tool fixture included reasoning, a 24-level list and a 2,500-line code block. The clipboard contained 35,757 characters including the end marker. A full byte comparison of copied text was not performed. |
| Mock agents and reconnect | Startup failure, slow launch, process exit, malformed, truncated and out-of-order input, rapid stream, tool cancellation and pending manual permission all completed the bounded driver sequence. Malformed input followed by valid input displayed one reply. Duplicate event produced one reply. Cancellation followed by retry showed only SECOND REPLY. The last chat request contained 2, 4, 6 and 8 only. Three fixture BrokenPipeError exceptions on one-way unload callbacks are explained in the earlier repair section. No paid calls or real agents. See `expanded/*.txt`, `distinct.txt`, `duplicate.txt`, `rec.txt` and screenshots. |

For a guest replay use the same snapshotted environment, package and isolated profile instructions below, substituting `resolved/guest` for `final/guest`. Place the additional Python files and shell script from `expanded/` in the same guest working directory before starting. The commands below run in the disposable guest. The initial and repeat services have the same limits as the intermediate run. Inspect the service journals and stderr even if a completion marker is present.

```bash
cd /home/orbit/acrux-lab
sha256sum -c app.sha256
bash guest-test.sh
timeout 550 bash -c 'until test -f finished; do sleep 5; done' && bash guest-expanded.sh
timeout 1360 bash -c 'until test -f expanded/finished; do sleep 5; done' && bash guest-repeat.sh
timeout 4460 bash -c 'until test -f repeat/finished; do sleep 10; done'
```

### Launch and idle measurements on the final guest build

All 50 launches mapped a window and exited 0 with no surviving process group. Median map time was 338.5 ms, nearest-rank p95 was 370 ms and the slowest was 535 ms. Median sampled RSS for the first and last ten was 170.0 and 169.7 MiB. The individual launch samples had 15–17 threads, 16 descriptors and no direct children. No accumulating startup resources were detected by those checks.

| Idle, 30 min each | Samples | Average CPU, one core | Median RSS | Median PSS | Threads / FDs / children |
|---|---:|---:|---:|---:|---:|
| Full effects | 61 | 17.11% | 195.45 MiB | 172.90 MiB | 15 / 16 / 0 |
| No effects | 61 | 10.00% | 198.05 MiB | 175.30 MiB | 15 / 16 / 0 |

CPU uses the change in process ticks at 100 ticks per second divided by elapsed sample time. Both processes exited 0 with no remaining process group. The guest kernel check on this boot found no OOM or segfault records. See `resolved/guest/repeat/{idle,repeat}.jsonl`. After the final checks the copy shut down normally. VirtualBox restored the intended snapshot and confirmed its UUID and powered-off state in `resolved/restored.txt`. The test copy was unregistered from its private registry. The original guest, its disks and settings remained untouched.

```mermaid
xychart-beta
    title "Guest idle RSS in MiB, full effects then no effects"
    x-axis "Elapsed minutes" [0,5,10,15,20,25,30]
    y-axis "MiB" 165 --> 205
    line [173.49,195.34,195.35,195.29,195.45,195.45,195.38]
    line [180.02,198.05,198.05,198.05,198.05,198.63,198.05]
```

### Retained state found by profiling

| Defect and evidence | Cause, correction and regression |
|---|---|
| P1 · closed agent tabs left editor, scroll and animation state behind. Expected the original draft and only live state to survive. On `ecb0160`, 36 cycles of closing 16 new tabs left 4,519 entries. | `6df9203` releases recorded scroll and text state in `src/ui/mod.rs` and uses a frame cache for transitions. The same test ended at 67 entries. See `tests/tabs.rs:71` for repeated single and bulk closes and draft preservation. |
| P1 · egui scroll animations survived closed tabs. In a separate 120-cycle probe on `6df9203` the sampled hash-table allocation site grew to about 1,793 KiB. On `bc073f2` that dropped to 897 KiB. The site aggregates multiple callers. | egui 0.37 keeps these transitions outside its normal UI data store. `bc073f2` clears the animation manager when closing an agent with recorded scrolls. A surviving built-in fade can snap to its target because egui only exposes a context-wide reset. Drafts and scroll offsets are stored separately. See `closing_a_rendered_agent_forgets_scrollbar_animations` and the shutdown path in `src/ui/mod.rs`. Prefer per-ID release if egui exposes it later. |
| P1 · stale keyboard targets. The full stack on `bc073f2` led through `Focus::interested_in_focus`, despite the optimized hash-table symbol naming `BoolAnim`. The table occupied 917,509 bytes at cycle 120. The cache went from 179 entries at baseline to 454, 562, 792, 822 and 927. After warmup, each additional agent left five entries. The fixed-tab run lacked comparable sampled growth. | egui 0.37 inserts new targets in `memory/mod.rs:659` and prunes on directional navigation at lines 637 and 737. No arrow navigation was needed for tab churn. `5bc6ba6` calls `ignore_focus` on shutdown in `src/ui/mod.rs:210`, including generated attachment and session IDs from `src/ui/composer.rs:275` and `src/ui/inspector/sessions.rs:192`. The tab, close and rename controls share IDs with `src/ui/tabs/strip.rs:220,356`. The new test `closing_tabs_forgets_only_their_focus_targets` covers explicit and generated focus, removal of tracking state and preservation of another tab's focus. The matching short probe counted 424, 427, 427, 427 and 427 after baseline. |

The Linux allocation comparison used an accelerated copy of the demo workload. Each of 120 cycles had 308 active ticks, alternating 10, 25 and 50 tabs, then 40 idle ticks back at four. The control held 25 tabs until recovery. The demo updates every fourth active tick with synthetic Unicode text. The same two sizes alternate in both workloads. The probe reads jemalloc live allocation counters and dumps sampled live stacks at cycles 1, 30, 60, 120 and 121. One allocation is sampled per 128 KiB of allocation traffic on average. These runs measure retention. They skip wall-clock sleeps and do not measure interactive performance.

| Churn, Linux release | Median live MiB, first / last 15 idle samples | Estimated KiB at shared reserve site, cycles 30 / 60 / 120 |
|---|---:|---:|
| `6df9203` | 26.02 / 27.87 | 269 / 926 / 1,793 |
| `bc073f2` | 25.94 / 26.91 | no sample / 463 / 897 |
| `5bc6ba6` | 25.85 / 26.53 | no sample / 158 / 158 |

A missing sample is inconclusive. The last two samples for the focus allocation have the same size and stack. Other retained allocations include glyphs and meshes. Neither this table nor returning to four tabs establishes that all heaps returned to baseline. The direct cache counts carry more weight for this specific bug.

In the separate full-length cache probe (`resolved/focus/churn.csv`), focus counts ranged from 423 to 427 after closing back to four tabs, with 427 in 111 of 120 idle samples. The fixed control ranged from 528 to 532 while it held 25 tabs. Both ended at 427 after recovery. The count is independent of the sampled stack names. The latest burst cycle finished with 69 entries in the egui data map and three text editors. These are separate stores from the focus cache.

### Additional reproduction notes

Use the matching source revision and release build flags in the repair instructions below. Set `D` to an isolated scratch directory containing the extracted evidence. Create private empty `home`, `run` and `work` directories, with `run` mode 0700. Use a fresh copy of the evidence for replay because outputs are overwritten. The Rust probe scripts expect the recorded openSUSE Cargo layout under `$D/target/release/build/*/*/out`, one matching rlib per crate, GNU addr2line, Python 3 and system jemalloc with profiling support. Run each build separately. Re-symbolize before replacing the linked executable.

```bash
export D CARGO_TARGET_DIR="$D/target"
bash "$D/resolved/host-profile.sh"
bash "$D/resolved/quiet/run.sh"
(cd "$D/resolved/alloc" && bash run.sh && python3 analyze.py >analysis.txt)
(cd "$D/resolved/focus" && bash run.sh && bash count.sh)
```

The shortened diagnostic skips 97 active ticks per cycle after visiting the tabs. The separate count probe keeps the full schedule. It reads the debug representation of egui 0.37 memory only in the probe. The trace on the earlier build used a disposable egui source copy to log new registrations with backtraces. `verified/focus/trace.log` records the originating widgets. The first unpatched standalone probe invocation omitted its required mode argument and panicked in the wrapper before starting the application. The corrected probe took `churn`. For that diagnostic, use the `bc073f2` source export in `$D/probesrc`, copy the cached egui 0.37.0 source to `$D/probe-egui`, and run the following in a fresh scratch directory with the environment above. No dependency instrumentation shipped.

```bash
patch -d "$D/probe-egui" -p1 < "$D/verified/focus/trace.patch"
cp "$D/verified/focus/trace.rs" "$D/probesrc/examples/focus.rs"
printf '\n[patch.crates-io]\negui = { path = "%s/probe-egui" }\n' "$D" >> "$D/probesrc/Cargo.toml"
bash "$D/verified/focus/trace.sh"
```

### Evidence index

The private archive `~/.local/state/acrux-stress/acrux-repair-evidence-2026-12-19.tar.gz` contains an illustrated report, diagnostics and the SHA-256 manifest. The same files are available under `~/.local/state/acrux-stress/repair.bOpd7G2S/`. The subdirectories `baseline`, `after`, `final`, `verified` and `resolved` correspond to `7df3943`, `ecb0160`, `6df9203`, `bc073f2` and `5bc6ba6` respectively. The latest guest and profiler results are in `resolved`. The original campaign has its own archive at `~/.local/state/acrux-stress/acrux-stress-2026-12-18.tar.gz`. The guest package and screenshots remain outside source control.

## Intermediate repair verification · 18–19 December 2026

**Candidate `6df92032eee9607e4565accab9d5c8be18a8ea26` · 1.0.0-pre.** All six originally confirmed defects passed their targeted retests. Profiling uncovered a seventh defect, retained state after closing tabs. That regression now passes too. **Release remains on hold** pending an explanation of the ARM Mac memory trend and the remaining coverage gaps. This section records the earlier decision at that revision. See the December 19 decision above for the latest results. No protocol, layout, release or tag changes.

### Repairs and regression evidence

| Finding | Change and observed behavior |
|---|---|
| P0 · wide-line startup loop | `41d13f4` checks loaded UTF-8 lines before shaping. The existing read-error guard blocks saving and suggests Hex above 64 KiB per line, excluding LF and CRLF terminators. This new load limit does not truncate text or impose a typing limit. Two starts on the same saved profile with 1 MiB of ASCII on one line exited 0 at 164.5 and 154.3 MiB settled RSS. The same number of bytes in short rows opened normally. All hashes matched the originals. Unit coverage includes the UTF-8 byte boundary, refused save and Hex fallback. |
| P0 · descriptor exhaustion | `41d13f4` checks for 16 free descriptors on Unix and prepares the agent runtime before entering the guarded renderer. At limits 14, 16 and 18, the guest exited 1 before opening a window with guidance to check `ulimit -n`. At 24 it opened. All four unrestricted restarts exited 0. Linux CI also checked the error text and status at 16. At the lowest limits the user must free descriptors or raise the limit. |
| P2 · cancelled turn contaminates retry | `a0e0ce0` retires the active Claude worker generation and restarts the worker, resuming a known session when available. With no known session ID the replacement starts fresh. Both delayed guest retries showed only SECOND REPLY, with two launches and one result. The offline integration test now also checks cancellation and resumed identity. |
| P2 · replayed assistant message | `a0e0ce0` filters identical, identified assistant events within a turn. In both guest runs a duplicate produced one reply. Regression cases retain different blocks, parents, message IDs and subsequent turns. Unidentified repeated text deltas remain legal. |
| P2 · refused prompt reused | `a0e0ce0` adds the prompt and answer to local history together on success. In two guest trials the final request contained 2, 4, 6 and 8 only. Incomplete turns 1, 3 and 5 and refused prompt 7 stayed out. This also means incomplete turns are omitted from later local model context. Each run logged three Python BrokenPipeError exceptions when the fixture answered fire-and-forget unload requests to /api/generate during shutdown. The client closes those sockets immediately in `unload_ollama_model`. No chat response triggered these exceptions. Both app exits were 0. |
| P2 · invalid Mac filenames | `ecb0160` keeps the disk round trip on supporting filesystems. When macOS rejects the bytes with error 92 the tests pass the invalid OS string to the same entry conversion and editor opening logic. The original collision, tab and recent-file assertions passed on both architectures. |
| P1 · retained UI state after closing tabs | Confirmed during profiling on `ecb0160`. After each 16-tab cycle another 122 egui entries survived, including 16 text editors and 42 scroll states. `6df9203` removes agent edit and scroll state on shutdown, keeps parked sessions intact and expires unused animation values with egui's frame cache. The repeat held at 67 entries and three text editors. `tests/tabs.rs` exercises single and bulk closes and checks that the original draft and editor state survive. |

### Intermediate checks

[Desktop checks](https://github.com/Chlebqowy/acrux/actions/runs/50298190905) passed 532 Linux tests and all six x86-64 and ARM64 packaging jobs on Linux, Windows and macOS. Publishing was skipped. [Mac checks](https://github.com/Chlebqowy/acrux/actions/runs/50298163422) passed 530 tests on each architecture. Both suites included ignored tests, with zero failed or ignored. Example tests and Clippy with warnings denied passed. The [Intel repeat](https://github.com/Chlebqowy/acrux/actions/runs/50303622230) passed. The [earlier package run](https://github.com/Chlebqowy/acrux/actions/runs/50295605172) on `ecb0160` failed in x86-64 openSUSE repository metadata retrieval with HTTP 403. The candidate completed the same step. No test or packaging check was removed.

The x86-64 Debian package SHA-256 was `48cc5ace495ad1d85383f003226a1c64e109b4007211196f22531bc53b9ca868` on both sides of the transfer. Reused the isolated Debian 13.8 guest described below, recovery snapshot `1be5ea23-e85d-456d-80e5-f9e0f9efa7d7`, 2 vCPUs, 2 GiB, software Vulkan. No kernel OOM events. Verified normal shutdown and snapshot restoration, then removed the test copy and temporary SSH key. The original VM was untouched.

All 50 repeated launches exited cleanly without a surviving process group. Median map time was 373 ms, p95 427 ms, maximum 658 ms. First and last ten median RSS values were 177.8 and 170.5 MiB. Both 30-minute idle cases produced 61 samples, 15 threads, 16 descriptors and zero children throughout sampling.

| Guest idle | CPU, one core | Median RSS | Median PSS |
|---|---:|---:|---:|
| Full | 17.12% | 197.5 MiB | 175.0 MiB |
| None | 9.05% | 197.4 MiB | 174.8 MiB |

### Profiling and retention

Linux host on openSUSE Tumbleweed, Intel Core i5-10400F, 31 GiB RAM, NVIDIA RTX 5070 driver 620.85.02. Optimized locked builds with LTO disabled, 16 codegen units, debug information stripped. Disposable profile, isolated network namespace and no credentials. These are offscreen samples. Driver logs showed the harness preferred software when both adapters were available. NVIDIA-only trials explicitly selected the hardware ICD. The first baseline default run had a 523.85 ms maximum which did not repeat. Its cause is unresolved.

| Host release metric | `7df3943` before | `6df9203` intermediate |
|---|---:|---:|
| Streaming UI p95 full / none, 2,000 frames per mode | 2.41 / 1.25 ms | 1.98 / 0.97 ms |
| Tessellation p95 full / none | 0.64 / 0.57 ms | 0.37 / 0.35 ms |
| Heavy conversation / 500-line editor UI p95 | 4.94 / 1.20 ms | 4.00 / 0.89 ms |
| Estimated streaming fill full / none, screen areas | 6.18 / 2.52 | 6.18 / 2.52 |
| Warm llvmpipe full render medians, two trials | 43.38 / 43.28 ms | 35.79 / 35.18 ms |
| RTX 5070 full render medians, two trials | 17.62 / 16.67 ms | 12.86 / 14.21 ms |
| Normal allocator RSS after 180 s plus recovery | 51.4 MiB | 52.5 MiB |

The rendering cases have ten samples per mode including readback. Differences do not establish native frame rates or causal speedups. The 720×480 and 1440×900 screenshots retained the composer. The small screenshot still shows a clipped lower sidebar and the existing potential overflow warning. Native scroll reachability remains open.

The retention diagnostic used a scratch copy of `examples/endurance.rs` linked to release libraries. It advanced workload time by half a second per tick without sleeping. Over 36 cycles it selected 20 tabs in active periods and closed back to four in idle periods. The control kept 20 tabs across idle intervals and returned to four at recovery. Both used the same frame count, alternating sizes and synthetic updates. The control went from 248 retained entries at recovery to 66 after the fix. The churn run went from 4,519 to 67. This test isolates retained state and is unsuitable for timing.

```mermaid
xychart-beta
    title "Retained egui entries after closing back to four tabs, before then after"
    x-axis "Completed cycles" [1,6,12,18,24,30,36]
    y-axis "Entries" 0 --> 4600
    line [249,859,1591,2323,3055,3787,4519]
    line [67,67,67,67,67,67,67]
```

The 180 s Linux run used five threads and nine descriptors through recovery. A separate jemalloc trial sampled one allocation per 64 KiB on average, with heap dumps every 128 MiB of allocation traffic. The last ten periodic dumps had estimated median live sizes of 24.9 MiB before and 26.9 MiB after. Sampling, allocator caches and differently timed phases limit that comparison. The state-count regression is stronger evidence of this specific fix than a single RSS or sampled heap value.


### macOS comparison

The two ARM release jobs ran the same headless two-hour workload with 120 cycles, a ten-second baseline and one minute of recovery on macOS 15.8.3, 3 CPUs and 7 GiB. See the [pre-cleanup control](https://github.com/Chlebqowy/acrux/actions/runs/50295599432) and [intermediate candidate](https://github.com/Chlebqowy/acrux/actions/runs/50298163422). Both reached recovery with four tabs. Neither recorded stderr. Each had 241 post-start samples with five threads, 13 descriptors and no direct children.

| ARM64 | `ecb0160` control | `6df9203` intermediate |
|---|---:|---:|
| Frames in complete windows | 41,622 | 41,571 |
| Streaming UI p95 full / none | 3.00 / 1.49 ms | 2.47 / 0.68 ms |
| Median five-second p95 at 10 / 25 / 50 tabs | 11.76 / 11.39 / 11.68 ms | 9.25 / 9.08 / 9.56 ms |
| Worst step | 96.29 ms | 71.08 ms |
| Median recovery p95 | 4.58 ms | 3.91 ms |
| CPU median / maximum | 3.0% / 10.9% | 2.8% / 9.0% |
| First post-start → last RSS | 48.0 → 70.0 MiB | 47.8 → 71.1 MiB |
| Net increase | 21.9 MiB | 23.3 MiB |

```mermaid
xychart-beta
    title "ARM64 RSS in MiB, control then intermediate, medians of 20 consecutive samples"
    x-axis "Approximate minutes elapsed" [10,20,30,40,50,60,70,80,90,100,110,120]
    y-axis "MiB" 45 --> 75
    line [53.8,58.5,60.5,62.2,63.8,64.8,65.7,66.3,68.9,69.2,69.6,69.8]
    line [53.7,56.7,58.9,61.6,64.3,65.7,66.9,67.8,68.9,69.6,69.9,70.9]
```

**Open P2 investigation.** Both ARM traces were nondecreasing. The last three samples held steady, but the control also did that. Removing stale egui entries did not eliminate this growth. RSS includes allocator and framework caches. There is no Mac live-object trace establishing a leak. Capture retained allocations at matching phases on macOS and compare fixed tabs with churn over a longer recovery period.

Intel Mac streaming p95 with full effects measured 2.46 ms on the control and 4.66 and 5.42 ms in the two intermediate jobs. Full tessellation also rose from 0.50 to 0.91 and 1.08 ms with unchanged geometry. The earlier historical Intel result was 6.09 ms. The two intermediate runs had similar UI medians of 3.04 and 2.96 ms. Runner variability is plausible, but a matched comparison on the same host is needed to rule out a regression. The repeat included a 223.91 ms maximum. Intel workload durations were three minutes, separate from the ARM endurance campaign.

### Replay and remaining work

The local repair evidence is under `~/.local/state/acrux-stress/repair.bOpd7G2S/`. The directories `baseline`, `after` and `final` correspond to `7df3943`, `ecb0160` and `6df9203`. The illustrated report includes guest and host images. See `final/guest/long.jsonl`, `fd*.log`, `fd*.jsonl`, `distinct.txt`, `rec.txt`, `repeat/repeat.jsonl` and `repeat/idle.jsonl`. For read-only row probes the applicable check is equality of before and after hashes. The inherited generic expected field describes an edit that these probes did not perform.

Use a disposable build directory with the selected revision, a private HOME and XDG directories, pre-fetched dependencies and the prerequisites below. Linux measurements used the release profile shown here. The Mac workflows and original guest setup are described in the historical section.

```bash
export CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export CARGO_PROFILE_RELEASE_STRIP=debuginfo CARGO_BUILD_JOBS=4
cargo build --offline --locked --release --example profile --example endurance --example screenshot --bin acrux-ai
cargo test --offline --locked --workspace --no-fail-fast -- --include-ignored
cargo test --offline --locked --workspace --examples -- --include-ignored
cargo clippy --locked --offline --workspace --all-targets -- -D warnings
bin="${CARGO_TARGET_DIR:-target}/release/examples"
export ACRUX_DEMO=populated WGPU_BACKEND=vulkan
unshare -Urn -- "$bin/profile" --cpu
unshare -Urn -- "$bin/profile" --fill
unshare -Urn -- "$bin/profile"
VK_DRIVER_FILES=/usr/share/vulkan/icd.d/nvidia_icd.x86_64.json unshare -Urn -- "$bin/profile"
VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json LP_NUM_THREADS=4 unshare -Urn -- "$bin/profile"
ACRUX_DEMO_TABS=claude,editor,terminal,files unshare -Urn -- "$bin/endurance" 180
```

For the exact guest retest, copy the contents of `final/guest` matching `*.py`, `app.deb`, `app.sha256`, `claude`, `peer`, `distinct` and `guest-*.sh` into an empty `/home/orbit/acrux-lab` on a snapshotted copy. Inside that guest run the following. Both services run detached. Wait for the first marker before starting the repeat and collect the second service's outputs after its marker. Check the service journal and results, including stderr.

```bash
cd /home/orbit/acrux-lab
sha256sum -c app.sha256
bash guest-test.sh
timeout 550 bash -c 'until test -f finished; do sleep 5; done' && bash guest-repeat.sh
timeout 4460 bash -c 'until test -f repeat/finished; do sleep 10; done'
```

At this stage the decision was **NO-GO** under the specified gates. Prioritize the unexplained ARM memory growth, the Intel timing discrepancy, and the native and remote recovery gaps described below. The Mac workload was headless. Windows installer successes do not cover the unavailable Windows QEMU desktop. This targeted retest did not rerun every historical stress scenario on the intermediate candidate.

---

## Original campaign · historical results before repairs

The following findings and acceptance table describe the original builds. Use the December 19 release decision above for current status.

**NO-GO · 17–18 December 2026 · version 1.0.0-pre**

Two reproducible startup failures under memory and descriptor pressure, two failed macOS tests per architecture, incorrect attribution of agent replies, and unexplained memory growth block approval. In the checksum-verified cases, previously saved bytes survived interrupted or refused writes. No persistent deadlock was confirmed. A passing installer or a zero exit status alone is insufficient to certify this application.

The scope was revised to two hours for endurance. Work on the repository continued during this exercise. These results apply to the commits below. The branch advanced to `101e756` before the report was written. They do not cover the later remote-session changes or uncommitted edits.

## Builds and evidence

| Source | Environment and result |
|---|---|
| `b150d030fb61c9d5414287fc35bd50821f437f1e` | [Original standard run](https://github.com/Chlebqowy/acrux/actions/runs/50143630687). 507 Linux tests passed, zero ignored. Lint and six packaging jobs passed after an ARM Mac capacity retry. Primary guest launch, idle and failure campaign. |
| `e5b6ceeda298fde1fe6355c254222c661d5c21b4` | [ARM tests](https://github.com/Chlebqowy/acrux/actions/runs/50144887875/job/154626800115) and [ARM endurance](https://github.com/Chlebqowy/acrux/actions/runs/50148198754/job/154638449370). macOS 15.8.3 build 24H241, ARM64, 3 CPUs, 7 GiB. |
| `0b9e01823a7488e51af7eebb79d1a108dadc5519` | [Intel tests and release probe](https://github.com/Chlebqowy/acrux/actions/runs/50152690285). Same Mac application source as e5b6cee, only the workflow changed. macOS 15.8.3 build 24H241, x86-64, 4 CPUs, 14 GiB, Apple paravirtualized graphics, Metal 2 reported. [Second standard run](https://github.com/Chlebqowy/acrux/actions/runs/50177778296) passed 521 Linux tests, zero ignored, lint and all six packaging jobs. Guest retest of priority cases. |

Each Mac workspace run passed **518**, failed **2**, ignored **0**. Both example-test invocations compiled the examples with zero tests. Clippy passed on both. Both broader Mac workflow attempts were cancelled after collecting completed jobs and stopping superseded Intel setup work. ARM capacity prevented one release and one test attempt acquiring a runner. Intel Homebrew built dependencies from source and one setup failed downloading dependencies. The subsequent offline example and lint steps lacked `anyhow`. A pinned Fish installer resolved setup in the Intel-only run. The two test failures remained. No test assertions were disabled. Standard public-repository runners only. No paid runners or live agent requests were used. No release was published and no version tag changed.

Windows x64 and ARM64 jobs tested installation, PATH, shortcut, update and removal. Mac installer jobs checked installation, signing and `--help`. Linux x86-64 and ARM64 jobs checked packages. None of these jobs certifies native interactive performance. The separate Windows QEMU guest was unavailable. The root-owned storage mount could not be traversed by this account.

### Guest isolation

A private copy of the existing Windows-managed `orbit-linux` definition, VDI and seed ISO ran under VirtualBox 7.2.22 on openSUSE. UUID `b4462ac1-c2ac-4959-941b-ff622507b66c` matched the registration. The copy was powered off before snapshot `preflight` (`66fe26f7-6c55-4b4a-9110-af94c011ae65`). The source disk stayed outside the test registry. The original guest was never started. Debian 13, Linux 6.12.118+deb13-cloud-amd64, 2 vCPUs, 2 GiB RAM, no swap, 12 GiB root with 7 GiB free, VMSVGA, Xvfb 1440×900×24. Release process maps confirmed Mesa lavapipe via `libvulkan_lvp.so`. Test services ran as orbit under systemd PrivateNetwork with disposable HOME and XDG directories. SSH used the guest test key on localhost. No live agent traffic. The guest lacked Cargo and Fish, so debug suites ran in CI. Guest panic traces came from release binaries with backtraces enabled. Dedicated debug reproduction of those panics remains outstanding.

Both standard builds used locked dependencies, stable Rust, release LTO off, 16 codegen units, debug information stripped. Mac probes used stable Rust 1.100.1, release LTO off, 16 codegen units, deployment target 11.0. The Mac endurance probe executes the application UI and tessellation in-process without a native window. Separate screenshot tests ran offscreen. The ARM graphics adapter was not identified.

Debian artifact SHA-256 values were checked before and after transfer.

```text
b150d03  e644aa170a060307326e29770e604af97b4739073bc83dedab6d15c203aa4ff0
0b9e018  5aac0d07611888eaeec7eb9697bcba674452cf9184ca0c5fdc9268acb158709e
```

The local evidence bundle lives under `~/.local/state/acrux-stress/2026-12-18/`. Paths below refer to that directory. It contains raw data, guest probes, images and a copy of this report. Only test infrastructure and the textual report belong in source control.

## Baselines and endurance measurements

### Linux startup and idle

The first process mapped its X window in 1.140 s. This is a first-run proxy with an unpacked binary. The disk cache was not flushed. A preliminary sequence lost its X connection on launch 25 after 24 successes. SSH returned 255 and the service wrapper returned 120. `first/warm24.log` records a winit display error. Causality remains uncertain. Two fresh detached sequences then completed 50/50 each, with X resets disabled and enabled respectively. Median time to map was 388 ms and 412 ms. The first detached set had p95 459 ms, maximum 599 ms. Mapping excludes time to a usable first frame.

Each run sent WM_DELETE_WINDOW, required exit 0 within 12 s and checked the process group. Zero surviving groups. For the first 50, median RSS about one second after mapping was 168.6 MiB, PSS 145.9 MiB, 15–17 threads, 16 descriptors, zero children. Median RSS for the first and last ten was 173.1 and 168.5 MiB. No cross-launch accumulation was observed.

| Populated demo, 61 samples each | CPU, one core | Median RSS | Median PSS | Max RSS | Threads / FDs / children |
|---|---:|---:|---:|---:|---|
| Full effects, 30 minutes | 17.54% | 193.1 MiB | 170.7 MiB | 203.6 MiB | 15 / 16 / 0 |
| No effects, 30 minutes | 9.21% | 189.0 MiB | 166.5 MiB | 198.2 MiB | 15 / 16 / 0 |

CPU uses the change in user plus system ticks at 100 Hz over 1,800 seconds. Short startup samples were much higher. The no-effects case still consumed CPU. The populated demo includes status content. Exact repaint frequency and the source of the residual work were not measured. Both runs ended cleanly. RSS fluctuated and returned near the five-minute level.

```mermaid
xychart-beta
    title "Linux RSS in MiB, full effects then no effects"
    x-axis "Minutes" [0, 5, 10, 15, 20, 25, 30]
    y-axis "MiB" 160 --> 210
    line [172.6,193.1,193.1,193.1,193.1,193.1,193.1]
    line [168.6,189.0,189.0,189.0,198.2,189.0,189.0]
```

### macOS

CPU-only streaming profiler, 2,000 frames per effects mode. UI time excludes tessellation, display and readback.

| Runner | Full UI p50 / p95 | None UI p50 / p95 | Full / none tessellation p95 |
|---|---|---|---|
| ARM64 | 0.88 / 3.01 ms | 0.32 / 1.30 ms | 0.74 / 0.61 ms |
| Intel | 2.80 / 6.09 ms | 0.87 / 3.87 ms | 1.43 / 1.16 ms |

One persistent ARM app instance ran for 10 seconds of baseline, 7,200 seconds of workload and 60 seconds of recovery. It completed 120 cycles, 40 s active then 20 s idle. Four base tabs represented a conversation, editor, terminal and files. Active cycles grew to 10, 25 or 50 tabs, changed focus, replaced the first agent snapshot every fourth tick with bounded Unicode text, and alternated 720×480 and 1440×900. Idle cycles restored the original snapshot, size and four tabs. Active ticks requested 50 ms intervals and idle ticks 500 ms. Separate guest runs covered real PTYs, saves and connection failures. Workspace transitions remain unverified. This headless workload did not run those actions continuously. Intel ran a three-minute smoke workload.

| Metric | ARM64 | Intel |
|---|---:|---:|
| Frames in complete sampling windows | 41,558 | 1,319 |
| Longest measured step including UI and tessellation | 85.97 ms | 240.38 ms |
| Median of five-second p95s at 10 / 25 / 50 tabs, ms | 11.53 / 10.99 / 11.61 | 22.29 / 9.29 / 9.50 |
| Recovery median of window p95s | 3.46 ms | 2.71 ms |
| First post-start / final sampled RSS | 46.6 / 71.3 MiB | 44.0 / 47.1 MiB |
| Post-start threads / descriptors / direct children | 5 / 13 / 0 | 5 / 13 / 0 |

Both worst steps fell in the first 10-tab cycle. No matched historical benchmark establishes a regression. Window p95s are not pooled percentiles. Five-second windows can straddle phase boundaries. Mac process samples were about 30 s apart. ARM median CPU was 3.4%, maximum 10.7%, final 0.1%. No workload stderr or UI assertion failures. No Mac PSS, GPU utilization, compositor frame rate or allocator profile was available.

```mermaid
xychart-beta
    title "ARM64 RSS, median of consecutive 20-sample groups"
    x-axis "Approximate minutes elapsed" [10,20,30,40,50,60,70,80,90,100,110,120]
    y-axis "MiB" 45 --> 75
    line [53.6,57.0,59.2,60.9,63.5,64.0,64.8,65.2,68.0,69.3,70.2,70.9]
```

## Findings in recommended repair order

Unless indicated, source locations refer to `0b9e018`. Severity follows the requested impact scale. The two startup failures require the stated limits. Neither was observed under ordinary startup conditions.

### P0 · Restoring one long line can prevent startup

**Confirmed under a 1,100 MiB service cap.** The app should open the document within budget or reject it while leaving the workspace usable. On the newer build, three independent attempts opening 1,048,576 ASCII a characters without a newline ended in a kernel cgroup OOM kill. Restarting one unchanged saved profile produced a fourth kill. Turning off restoration on that disposable profile restored normal startup. A fresh control also started. The kernel identified `acrux-ai` as the victim. The memory ceiling covered the app, Xvfb and controller jointly.

Reproduce with `rows.py editlong` in the bounded service described below. Keep the failed temporary profile and start with the same HOME, XDG paths and display setup. Compare `rows.py editrow64`, which uses 1 MiB in 64-byte rows. Compare the old binary on the identical single line. It survived a matched rerun at 985.1 MiB service peak. On b150d03, settled process RSS in MiB was 180.0 for 64-byte rows, 563.3 for 64 KiB, 588.8 for 256 KiB, 703.3 for 512 KiB, and 681.8 and 680.8 in two single-line runs. The newer 64-byte-row control used 197.6 MiB. The input retained SHA-256 `9bc1b2a288b26af7257a36277ae3816a7d4f16e89c1e7e77d0a5c48bad62b360` across failures.

Evidence in `linux-0b9e018/oom.log`, `hashes.txt`, `acrux-long-*.journal`, `acrux-reopen.journal` and `acrux-no-restore.jsonl`. Kernel excerpts include `Memory cgroup out of memory: Killed process 1819 (acrux-ai)` and the repeat `Killed process 2447 (acrux-ai)`. SIGKILL produces no Rust unwind trace.

Inspect `src/ui/editor/view.rs:574–608`, `src/ui/editor/highlight.rs:158–188`, and `src/ui/fonts.rs:31–40`. Whole-buffer layout and very wide rendered rows plausibly drive transient allocations. Font generation tracking changed between builds. Attribution to a particular change needs an allocation trace or bisect. Bound layout work for pathological lines and make failed restoration recoverable without reloading the same tab. Regression test both equal-size inputs in separate limited processes and require a responsive editor or actionable refusal, a successful restart and unchanged file hashes.

### P0 · Descriptor exhaustion leaves only a panic dialog

Both builds failed to reach a usable workspace at 14 and 16 descriptors. The older build also failed at 15. Dismissing the error at 14 left a blank window, even after F4. The window could close with status 0. At 18 the old build reported a session-load error. At 24 and 32 the startup panic did not recur. Unrestricted restarts succeeded.

Run `fd14.py fd14`, `fd16.py fd16` and `dismiss.py fd14`. Require a usable window or an actionable startup failure with a nonzero status. Inspect `linux-b150d03/fdlow0.png`, `fd140.png`, `fdlow1.png` and `linux-0b9e018/fd16.log`. At 14 Tokio failed to create a Unix stream at `tokio-1.54.1/src/signal/unix.rs:68:53`. At 16 the release trace reads in part

```text
panic: tokio runtime: Os { code: 24, kind: TooManyOpenFiles, message: "Too many open files" } [renderer]
  at src/ui/mod.rs:361:14
  core::result::unwrap_failed
  <acrux::ui::Acrux>::new
  <acrux::setup::SkyPass as acrux::render::RenderPass>::before
  <acrux::app::App>::frame_ui
```

Runtime creation in `src/ui/mod.rs:355–361` uses `expect` during guarded rendering (`src/app.rs:452–458`). Handle runtime initialization failure explicitly and provide a recoverable error or clean exit, including when a dependency panics. Add a Unix subprocess test with tight limits and assert the resulting UI state, stderr and exit status together.

### P2 · A stopped turn can contribute text to its successor

Both builds. Run `distinct.py stall`. Submit hello, stall the peer for 12 seconds, press Stop, submit retry, then let the peer finish the old turn before replying to the new one. The UI acknowledges the halt, yet the new prompt receives both FIRST LATE and SECOND REPLY. Only the second response belongs there. The mock intentionally ignores interruption. See `stalldistinct.png` and `distinct.log` in each Linux evidence directory.

`src/orbit/engine.rs:310–343` clears the active state immediately, and `src/orbit/backend.rs` sends an interrupt request. Incoming chunks lack a reliable cancelled-turn boundary on this path. Drain or isolate the prior turn before accepting new output. Test with two distinct IDs, a delayed first result and a new prompt before cancellation acknowledgement.

### P2 · Duplicate assistant event repeats reply text

Both builds. Run `agents.py duplicate`. A single user turn emits the same complete assistant object twice with ID once. The UI shows two adjoining copies of the reply. The normal control shows one. This reproduced in a fresh profile. See `linux-b150d03/duplicateend.png`, `duplicaterepeat.png`, `twice.log` and `linux-0b9e018/duplicate.txt`. No duplicate tool execution was established.

`src/orbit/backend.rs:1089–1117` suppresses full text after deltas but emits each repeated full block. Deduplicate identical complete events within the appropriate turn and parent scope. A parser test should deliver one chunk for a replay and preserve identical content from separate legitimate IDs.

### P2 · Refused local prompt enters the next request

Run `reconnect.py rec` on 0b9e018. Stop the loopback HTTP listener before test7. Wait through the visible unseen status, restore the listener, and submit test8 without explicitly resending test7. The next POST contains both, yet the UI still labels test7 unseen. The earlier prompt should remain unsent until an explicit retry or have its delivery state reconciled. The evidence shows inclusion in model context. There was no second standalone request. Evidence in `linux-0b9e018/rec.txt`, `recoffline.png`, `rec8.png` and the repeat `again.txt`.

`src/orbit/backend/local.rs:410–415,453–495` commits user history before connecting. The error branch does not roll it back. The visible status is in `src/ui/stream.rs:518`. Keep pending prompts separate from confirmed history and test the captured request body after a refused connection followed by a different prompt.

### P2 · Mac test fixtures assume arbitrary filename bytes

Both Mac architectures returned OS error 92, Illegal byte sequence, at `src/ui/file_manager/mod.rs:631` and `tests/key_modes.rs:605`. Run the two named tests below. They should exercise invalid filename handling. The filesystem rejected fixture creation before the intended assertions. Earlier Trash assertions passed. Evidence in `macos/{arm,intel}-tests/tests.log` and the two failed CI jobs. This is a confirmed test portability defect. Neither failure proves application data loss.

Keep the byte-collision assertions. Exercise invalid path handling through an injected entry or non-materialized OsString where the filesystem cannot create it. Retain the real filesystem round trip on supporting filesystems. Require both regression cases on Intel, ARM and Linux.

### P2 suspected · ARM RSS continued to grow

Reproduce the two-hour `endurance` example. Expected a stable working set after warm-up. All 241 post-start RSS samples were nondecreasing. The first and last differed by 24.7 MiB. The final three samples held at 72,976 KiB. One minute of recovery cannot distinguish allocator retention, caches and live objects. No leak is confirmed. See `macos/arm-release/process.csv` and `frames.csv`.

The workload repeatedly allocates new tab identities and replaces message snapshots (`examples/endurance.rs:51–85`). Tab count returned to four. Inspect retained allocations around `src/ui/mod.rs` tab closure and text cache lifetimes. Compare a fixed-tab control against tab churn, take live-object profiles at equal phases and extend idle recovery before setting a regression threshold. Avoid rejecting a build solely on transient RSS.

## Scenario coverage and limitations

### 1. Startup and idle

The baseline and both repeated-launch sets used a fresh empty directory, isolated empty config and populated demo on software Vulkan. A separate empty PATH case without demo opened, showed missing-agent setup and closed cleanly. The baseline section gives startup, process and idle metrics. Unmapping the streaming window for five seconds and remapping it completed. Xvfb lacked a window manager, so actual minimization, background focus scheduling, maximize transitions and suspend/resume are unverified. A forced Vulkan-only launch with a deliberately missing ICD returned 1 and a WGPU surface error. Removing the backend override with the same missing ICD opened successfully. No hardware acceleration claims follow.

### 2. UI

Mac assertions covered tab counts and active index. The streaming Linux demo received 12 size changes among 720×480, 960×640 and 1440×900, plus sidebar, inspector, settings, tab mode and Escape keys. It closed in the expected time. The demo logged missing Codex catalog warnings. Mac screenshots at minimum size and 1440×900 at 1.5 scale showed a visible composer. The smaller image showed clipped lower sidebar content. The layout report included an overflow warning for a code label against the tabs rectangle, as well as coordinates outside the window. Scrolling and layer clipping can explain such reports. No egui ID clashes were reported. Visual inspection did not establish an unreachable control. Compare `macos/arm-release/720x480.png` and its text report with the larger image. Recheck scroll reachability with a native window before changing layout. Exhaustive panel and menu combinations, theme churn, all dialogs, per-key focus, native DPI changes and lost-input counts remain unverified.

### 3. Large conversations

The guest restored 100, 1,000 and 10,000 synthetic JSONL messages, with alternating user and assistant records, Markdown, code fences, lists, a 16,000-character line, emoji, RTL and combining characters. The UI reached results 49, 499 and 4,999. RSS after interaction was about 183, 188 and 377 MiB respectively across these runs. Compare `agents.log`, `navigate.log` and `10000latest.png`. A separate fixture included 250 Edit tools and results, a 2,500-line code block, 24 levels of list indentation and 4,096 repeated reasoning phrases. The changes list reported 250 files. Folding, thought display and copy keys were sent. The isolated clipboard returned 35,757 characters and the expected end marker. The streamed fixture delivered 500 reasoning and 500 text deltas during resizes and reached 999. Session search, repeated switches across large histories, diff-by-diff validation, precise latency per history size, Unicode shaping correctness and counts of unchanged-message recomputation remain unverified.

### 4. Editor and files

| Fixture | Observed outcome |
|---|---|
| Empty, five-byte text, 1 MiB short rows, mixed CRLF and LF, symlink | Append probe, undo, redo and two saves produced the expected SHA-256 of the destination. Mixed result ended in hex `6162630d0a6465660a70726f6265`. |
| 10, 50 and 100 MiB | Original hashes preserved. The bounded read uses the 2 MiB limit in `src/ui/editor/mod.rs` and `src/ui/editor/hex.rs`. Oversized input reached the refusal path. No successful large-file edits claimed. |
| Invalid UTF-8 with NUL | Original four bytes unchanged. Separate malformed-text-only input remains untested. |
| 1 MiB long lines | See P0 above. No-edit rows report a generic expected field. Use equality of before and after for these and other no-edit cases. |
| Read-only file | Write refused, buffer stayed dirty. The initial 12 s close timeout was investigated. A repeat showed the unsaved-changes guard. Restoring write permission, saving and closing produced the expected hash. |
| External modification, rename, delete | Newer bytes retained after restart. Renamed destination retained the original hash. Save did not recreate missing paths. |
| 1,000 and 10,000 entries | Opened Unicode-named directory entries and exited. Exhaustive enumeration, latency per entry, deeply nested paths and moving across filesystems remain unverified. |

See `boundaries.jsonl`, `verify2.jsonl`, `faults.jsonl`, `retry.jsonl`. Initial slash-command attempts in `checks.jsonl` did not enter the editor because there was no connected agent. A mode shortcut in `verify.jsonl` moved focus away. Both were superseded by verified saved-tab runs. Existing unit tests covered split saves, failed saves, bracket handling and binary editor undo. Sustained typing/deletion, multicursor edits, interactive find and replace, concurrent independent writers, true workspace switching during saves and comprehensive split-view interaction remain untested.

### 5. Terminal and process management

Restored 1, 5, 10 and 20 Bash PTYs. Sent `seq 1 20000; sleep 60` in the focused terminal, resized ten times and closed with active shells. Verified the last line visually in the single-terminal control. The other shells were concurrent and mostly idle. Descriptor counts were 20, 32, 47 and 77. Thread counts after the workloads were 22, 30, 39 and 62. No tracked direct shell PID survived normal shutdown. See `verify2.jsonl` and `boundaries.jsonl`.

On 0b9e018 the initial keyboard-only attempt left focus in an exited terminal and did not open more shells. It was excluded. The verified repeat started from an agent, opened terminals with F5 and middle-clicked the occupied second tab at (580,28) to close. Ten distinct Bash PIDs, one explicit shell exit, nine closures during `sleep 12`, 19 total tracked shell and command PIDs. Each closure returned to 17 descriptors and zero surviving tracked PIDs. A separate ANSI and UTF-8 test rendered colored Latin, emoji, combining text and Arabic and exited with code 0. See `linux-0b9e018/closecycles.jsonl` and `term1unicode.png`.

Full-screen interactive applications, simultaneous high-volume output from all shells, exhaustive scrollback correctness, PTY enumeration across every phase and continuous zombie monitoring remain unverified.

### 6. Agents

The local peer adapted `tests/fixtures/claude.rs`. Normal and four-second delayed starts returned one reply. Startup exit 17, mid-turn exit 23 and truncated JSON followed by exit produced a process-exited state. Malformed input followed by a valid reply recovered. Result-before-content followed by another result showed one reply. Duplicate records and cancellation followed by retry failed as described above. Stop during a running synthetic tool marked it failed and returned the composer to idle. Manual mode displayed an approval card and shut down without approving. A stopped stream, abnormal restart and late response were separate scenarios. Auto mode alone did not display the card. No real tool action ran. A bounded stall does not prove indefinite timeout handling. Reconnect storms, termination exactly during session switching and recovery for every agent implementation remain untested.

### 7. Network and remote

The test service had only loopback. The first attempted HTTP fixture on b150d03 selected the mock CLI instead and was excluded. On 0b9e018 a local HTTP server responded with four pieces spaced 250, 40, 570 and 90 ms apart. Three responses lost their completion record and three completed. The first failed response displayed an incomplete-stream error. Six submissions reached six chat requests. Refusal on the seventh and reconnect on the eighth exposed the history defect above. This is local model HTTP. The workspace suite separately exercised pinned bridge shutdown, pending request cleanup, rejected stale writes, PTY reattachment and remote save guards. No live PC-link fault campaign was completed. Packet loss, repeated bridge reconnects under load, disappearance of a remote session, interrupted transfers and dropping an actual link during a remote save remain open.

### 8. Persistence and crash recovery

Each planned interruption used a disposable profile. Two editor saves, one tab preference update and one shutdown were killed after inotify reported a staging-file modification. The editor runs each left a 1,048,581-byte staging file. The previously saved file retained SHA-256 `91b6ff2eb97abc19525bb8d4692654a037e00ab246f0b3c290ad8b085ac86f1b` and valid preferences on restart. Stale temporary files remained present. An uncommitted append was lost, as expected. See `interrupt.jsonl`. The app also restarted after idle and terminal SIGKILL. Killing during rapid streaming produced one original submission and no second submission after restart. Full reconstruction of the interrupted turn was not verified.

Truncated and wrong-type preferences stayed in place through two launches, with an error on attempted overwrite. Empty directories, stale temporary preferences and a read-only configuration directory allowed startup. The read-only case logged permission errors. Cross-version migration, exact journal or session-save interruption, corruption of all config formats, abrupt shutdown during a workspace switch and power-loss durability remain unverified.

After a session gap the test guest was found powered off. The preceding VirtualBox log ended with a reference-count diagnostic. The cause was unresolved. No evidence attributed the shutdown to Acrux. Saved evidence was recovered and the isolated copy restarted. After testing, the guest shut down normally, snapshot restoration was verified against its UUID and power state in `ci/restored-vm.txt`, and the temporary VM copy and test key were removed. The original Windows-managed disk remained untouched.

### 9–11. Pressure, endurance and automation

Single-vCPU affinity, a 12 s bounded CPU load and a 384 MiB service limit allowed ordinary starts. The full-disk case used a private 2 MiB tmpfs with a mount and size check. At zero available blocks the save raised ENOSPC. The original hash survived restart. Guest root was never filled. Descriptor pressure and editor memory results are above. Slow I/O injection, combined sustained CPU and graphics saturation and a sustained reduced-memory endurance run remain open.

The two-hour Mac probe and shorter Intel control are detailed above. A native two-hour session with actual PTYs, editor saves, workspace changes and fault injection integrated in one loop remains untested. The revised duration superseded the four- and eight-hour targets. All desktop workspace and example tests were invoked with ignored tests included on the identified runners. No opt-in live tests, paid agents, native Android tests or real credentials were used. The existing suite was not rebuilt in the Debian guest.

## Reproduction and evidence

### macOS and workspace tests

The pinned workflow definitions are [ARM](https://github.com/Chlebqowy/acrux/blob/e5b6ceeda298fde1fe6355c254222c661d5c21b4/.github/workflows/macos-test.yml) and [Intel](https://github.com/Chlebqowy/acrux/blob/0b9e01823a7488e51af7eebb79d1a108dadc5519/.github/workflows/macos-test.yml). The following dispatches target the current branch tip, which has moved. Use the recorded revisions to compare historical results. The jobs set disposable HOME and XDG directories, install Fish for tests, prepare Cargo dependencies and set RUST_BACKTRACE=1. Use only a disposable runner without agent credentials.

```bash
gh workflow run macos-test.yml --ref main
gh workflow run macos-test.yml --ref main -f intel_only=true
```

Individual commands in the prepared environment follow. Run each independently so a failure does not mask another. The workflow records process statistics every 30 seconds and frame summaries every five seconds.

```bash
cargo +stable fetch --locked --target "$(rustc +stable -vV | awk '/^host:/ {print $2}')"
cargo +stable test --offline --workspace --locked --no-fail-fast -- --include-ignored
cargo +stable test --offline --workspace --locked --examples -- --include-ignored
cargo +stable clippy --offline --workspace --locked --all-targets -- -D warnings
cargo +stable test --offline --locked -p acrux-ai --lib ui::file_manager::tests::local_create_browse_and_trash -- --exact
cargo +stable test --offline --locked -p acrux-ai --test key_modes invalid_filename_cannot_select_a_different_tab_or_change_recent_files -- --exact
cargo +stable build --offline --release --locked --example profile --example endurance --example screenshot
target/release/examples/profile --cpu
ACRUX_DEMO=populated target/release/examples/screenshot --size 720x480 --scale 1 --no-palette --out "$RUNNER_TEMP/720x480.png"
ACRUX_DEMO=populated target/release/examples/screenshot --size 1440x900 --scale 1.5 --no-palette --out "$RUNNER_TEMP/1440x900.png"
exe="$PWD/target/release/examples/endurance"
(cd "$RUNNER_TEMP/work" && ACRUX_DEMO_TABS=claude,editor,terminal,files "$exe" 7200)
```

Use 180 seconds for the Intel smoke control. See `macos/{arm,intel}-release/` for the machine description, CSV series, profile, screenshot reports and stderr. Test output is in `macos/{arm,intel}-tests/`. Standard job summaries are in `ci/b150d03.txt` and `ci/0b9e018.txt`.

### Linux guest replay

Use the local evidence bundle. Its archived Python probes and both packages are required for exact guest replay. Keep the evidence read-only. Work only on a fresh isolated copy of the identified Debian guest, initially powered off and snapshotted. Use the orbit account, systemd with cgroup limits, Xvfb, xauth, xdotool, Python 3 with Tkinter, Pillow, Mesa software Vulkan and the installed runtime libraries. Avoid agent CLIs on system PATH. Copy each Linux evidence directory's `app.deb`, `*.py`, `claude`, `peer` and `distinct` into separate empty directories. The older build goes in `/home/orbit/acrux-lab`, the newer in its `latest` subdirectory. Do not copy previous profiles. These shell blocks run **inside the disposable guest only**.

```bash
cd /home/orbit/acrux-lab
sha256sum app.deb latest/app.deb
dpkg-deb -x app.deb pkg
mkdir tiny
(cd latest && dpkg-deb -x app.deb pkg && ln -s ../pkg oldpkg)
guest_probe() {
  sudo systemd-run --quiet --wait --pipe -p User=orbit -p PrivateNetwork=yes \
    -p "MemoryMax=${PROBE_MEMORY:-1100M}" -p TasksMax=160 -p RuntimeMaxSec=4000 \
    -p "WorkingDirectory=$PWD" \
    -p "TemporaryFileSystem=/home/orbit/acrux-lab/tiny:rw,size=2M,mode=1777" \
    xvfb-run -a -s "-screen 0 1440x900x24 -nolisten tcp ${X_RESET_FLAG--noreset}" python3 "$@"
}
guest_probe probe.py baseline
guest_probe probe.py repeat > repeat.jsonl
X_RESET_FLAG='' guest_probe probe.py repeat > reset.jsonl
guest_probe probe.py idle > idle.jsonl
guest_probe cases.py plain cfgbad cfgtype cfgstale readonly crashterm crash ui fd cpu nogpu
guest_probe saved.py edittext term1 term5 term10 term20 edit0 edit1 edit10 edit50 edit100 editlong editbinary editmixed editlink dir1000 dir10000
guest_probe retry.py editro
guest_probe fault.py editexternal editmove editdelete editfull nogpuauto fdlow
guest_probe interrupt.py editor editor prefs shutdown
guest_probe rows.py editrow64 editrow65536 editrow262144 editrow524288 editlong editlong
guest_probe agents.py normal 100 1000 10000 fail slow exit malformed truncated duplicate order stall
guest_probe navigate.py 1000 10000 stall
guest_probe heavy.py 250
guest_probe extra.py rapid permission tool stall
guest_probe manual.py permission
guest_probe distinct.py stall
guest_probe dismiss.py fd14
for limit in 14 15 16 18 24; do guest_probe "fd$limit.py" "fd$limit"; done
PROBE_MEMORY=384M guest_probe saved.py mem
timeout 12s sha256sum /dev/zero >/dev/null &
load_pid=$!
guest_probe saved.py cpu
wait "$load_pid" || test "$?" -eq 124
```

The wrapper uses synchronous collection for a guest console. Long collections used detached systemd services with `--no-block` and redirected output inside the guest after the SSH interruption. Save output and images between repeats because case names are reused. Review stderr, JSON records, process exits, journal entries and before/after hashes. Several drivers catch exceptions and continue. A successful driver exit alone is insufficient. Workload contents and timing sequences are fixed, with no randomized test input. Scheduling and temporary directory names vary.

```bash
cd /home/orbit/acrux-lab/latest
guest_probe fd14.py fd14
guest_probe fd16.py fd16
guest_probe agents.py duplicate
guest_probe distinct.py stall
guest_probe loop.py loop
guest_probe reconnect.py rec
guest_probe streamcrash.py rapid
guest_probe closecycles.py term1
guest_probe utf.py term1
guest_probe rows.py editrow64
guest_probe oldrows.py editlong
```

Run the following separately on the newer package, starting with no leftover profiles. A cgroup kill is expected on the affected build. Check the kernel journal after each failure. Only continue with the single retained synthetic profile. If the run succeeds and cleans up the profile, record that outcome and skip the restart commands. The archived restart probe refers to the original random directory name. Adjust that reference in the guest scratch copy only.

```bash
guest_probe rows.py editlong
sudo journalctl -k --grep='Memory cgroup out of memory' -n 5
(
  set -- tmp*/fixture.txt
  test "$#" -eq 1 && test -f "$1" || exit 1
  name=$(dirname "$1")
  sha256sum "$1"
  sed -i "s/tmp6pldon6w/$name/g" reopen.py
  guest_probe reopen.py mem
  sudo journalctl -k --grep='Memory cgroup out of memory' -n 5
  sed -i 's/^restore_tabs = true/restore_tabs = false/' "$name/cfg/acrux-ai/prefs.toml"
  grep '^restore_tabs = false' "$name/cfg/acrux-ai/prefs.toml" || exit 1
  guest_probe reopen.py mem
  sha256sum "$1"
)
```

Collect only the test outputs. Shut down the copy, restore its snapshot, verify power state and UUID, then retire the disposable copy. The evidence bundle includes a SHA-256 manifest. The illustrated copy of this report embeds selected boundary and failure screenshots from that bundle.

## Original release decision

| Gate | Decision |
|---|---|
| Zero P0 and P1 defects | **Failed**. Two confirmed startup blockers under constrained resources. No separate persistent deadlock or confirmed leak. |
| No unexplained crashes | **Open**. Four explained OOM kills and descriptor panics. The initial display disconnect and unexpected guest power state lack a definitive cause. |
| Integrity of saved data | Passed the hash checks performed. Interrupted session writes and remote edits still require coverage. |
| No orphan accumulation | Passed sampled normal shutdown and terminal closure checks. Continuous zombie and PTY monitoring is outstanding. |
| Predictable recovery | **Failed**. Restoring a long line can repeatedly kill startup. Cancellation, replay and refused requests can produce incorrect history. |
| All tests pass | **Failed**. Two failures on each Mac architecture. Linux suites passed at the specified revisions. |
| Stable resources and explained performance | **Open**. ARM growth remains unexplained. No native GPU benchmark or matched pre-release baseline. |
| Coverage | Partial. See the unverified cases in each phase. Windows installer checks cannot establish desktop behavior. |

**Hold 1.0.** First bound long-line layout and add a safe way to recover from failed tab restoration. Handle runtime initialization failure under low descriptor limits. Then fix turn attribution, replay handling and pending HTTP history, and repair the macOS fixtures without weakening their assertions. Before sign-off, rerun these regressions on one frozen candidate, collect a matched allocation profile, repeat the native interactive workload with real guest PTYs and disposable saves, and close the remote and platform coverage gaps. No application fixes were included in this exercise.
