# Acrux AI 1.0 stress and failure report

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

## Release decision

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
