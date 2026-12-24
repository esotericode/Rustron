//! System tools run on a worker. Never invoke a shell or put a network secret in argv.
use anyhow::{Context, Result, bail, ensure};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
#[derive(Clone, Debug, PartialEq)]
pub struct Network {
    pub ssid: String,
    pub security: String,
    pub active: bool,
    /// NetworkManager profiles that already hold this network's password.
    pub saved: Vec<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub addr: String,
    pub label: String,
    pub paired: bool,
    pub connected: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub name: String,
    pub label: String,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    /// Percent of full volume.
    pub volume: i32,
    pub muted: bool,
    pub outputs: Vec<Output>,
    /// Name of the output in use.
    pub current: String,
}
/// Facts about this console, for copying games to it.
#[derive(Clone, Debug, PartialEq)]
pub struct About {
    /// Empty without a network.
    pub address: String,
    pub space: String,
}
impl Network {
    pub fn is_open(&self) -> bool {
        self.security.is_empty() || self.security == "--"
    }
}
/// How hard to look for networks or devices.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Look {
    /// What the system already knows, for the status on the first page.
    Peek,
    /// The same at once, then newer results if they are old.
    Open,
    /// Search now.
    Scan,
}
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Topic {
    Wifi,
    Bluetooth,
    Sound,
    Power,
    About,
}
#[derive(Clone, Debug)]
pub enum Task {
    Wifi(Look),
    Join(Network),
    Use(Network),
    Forget(Network),
    Bluetooth(Look),
    Pair(Device),
    Connect(Device),
    Disconnect(Device),
    Remove(Device),
    Sound,
    Volume(i32, bool),
    SetOutput(String),
    About(PathBuf),
    Power(&'static str),
}
impl Task {
    pub fn topic(&self) -> Topic {
        use Task::*;
        match self {
            Wifi(_) | Join(_) | Use(_) | Forget(_) => Topic::Wifi,
            Bluetooth(_) | Pair(_) | Connect(_) | Disconnect(_) | Remove(_) => Topic::Bluetooth,
            Sound | Volume(..) | SetOutput(_) => Topic::Sound,
            Power(_) => Topic::Power,
            About(_) => Topic::About,
        }
    }
    /// Text for the box shown while the user has to wait. The rest runs quietly.
    pub fn waiting(&self) -> Option<&'static str> {
        use Task::*;
        Some(match self {
            Join(_) | Use(_) | Connect(_) => "Connecting…",
            Pair(_) => "Pairing…",
            Disconnect(_) => "Disconnecting…",
            Forget(_) | Remove(_) => "Forgetting…",
            Power(_) => "One moment…",
            _ => return None,
        })
    }
    /// Nobody asked for it, so a failure is not worth a message.
    pub fn is_peek(&self) -> bool {
        matches!(
            self,
            Task::Wifi(Look::Peek) | Task::Bluetooth(Look::Peek) | Task::Sound | Task::About(_)
        )
    }
}
#[derive(Debug)]
pub enum Response {
    Joined(String, Vec<Network>),
    Networks(Vec<Network>),
    Devices(Vec<Device>),
    Sound(Sound),
    About(About),
    Done,
}
// Only show fixed diagnostics for authentication. nmcli may include prompt
// text or user input in captured output, so never pass that output to the UI.
fn wifi_error(code: Option<i32>, stderr: &[u8]) -> &'static str {
    let error = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    if matches!(code, Some(3 | 124)) || error.contains("timed out") {
        "Wi-Fi connection timed out. Check the network and password, then try again."
    } else if error.contains("permission") || error.contains("not authorized") || error.contains("not allowed") {
        "NetworkManager denied permission. Use nmtui connect from an admin terminal."
    } else if error.contains("no network")
        || error.contains("ssid not found")
        || error.contains("no suitable device")
    {
        "Network unavailable. Go back and rescan for Wi-Fi."
    } else if error.contains("secret") || error.contains("password") || error.contains("psk") {
        "Wi-Fi authentication failed. Use Show to check the password and try again."
    } else {
        "NetworkManager could not connect. Try nmtui connect in Settings → Terminal."
    }
}
fn call(tool: &str, args: &[&str], password: Option<&str>) -> Result<String> {
    let mut process = Command::new("timeout")
        .args(["-k", "2", "40", tool])
        .args(args)
        .env("LC_ALL", "C.UTF-8")
        .env("NO_COLOR", "1")
        .stdin(if password.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("Starting {tool}"))?;
    if let Some(value) = password
        && let Some(mut pipe) = process.stdin.take()
    {
        let _ = writeln!(pipe, "{value}");
    }
    let output = process.wait_with_output()?;
    if !output.status.success() {
        if password.is_some() {
            bail!(wifi_error(output.status.code(), &output.stderr))
        }
        let err = String::from_utf8_lossy(&output.stderr);
        // PipeWire tools print harmless warnings first.
        let first = err
            .lines()
            .find(|l| !l.starts_with("W ") && !l.trim().is_empty())
            .unwrap_or("Check the device and service.");
        bail!("{tool}: {first}");
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
fn networks(raw: &str, saved: &[(String, String)]) -> Vec<Network> {
    let mut result: Vec<Network> = vec![];
    for line in raw.lines() {
        let Some((flag, data)) = line.split_once(':') else {
            continue;
        };
        let Some((ssid, sec)) = data.rsplit_once(':') else {
            continue;
        };
        if ssid.is_empty() {
            continue;
        }
        if let Some(known) = result.iter_mut().find(|n| n.ssid == ssid) {
            known.active |= flag == "*";
            continue;
        }
        result.push(Network {
            ssid: ssid.into(),
            security: sec.trim().to_owned(),
            active: flag == "*",
            saved: saved
                .iter()
                .filter(|(_, s)| s == ssid)
                .map(|(id, _)| id.clone())
                .collect(),
        });
    }
    // Known networks first. The rest stay in order of signal strength.
    result.sort_by_key(|n| (!n.active, n.saved.is_empty()));
    result
}
/// Saved Wi-Fi profiles as (UUID, network name).
fn profiles() -> Result<Vec<(String, String)>> {
    let list = call(
        "nmcli",
        &["-t", "-e", "no", "-f", "UUID,TYPE", "connection", "show"],
        None,
    )?;
    let ids = list.lines().filter_map(|l| l.strip_suffix(":802-11-wireless"));
    let mut found = vec![];
    for id in ids {
        let args = [
            "-e",
            "no",
            "-g",
            "802-11-wireless.ssid",
            "connection",
            "show",
            "uuid",
            id,
        ];
        // Another user's private profile may refuse to be read.
        if let Ok(ssid) = call("nmcli", &args, None) {
            found.push((id.to_owned(), ssid.trim_end_matches('\n').to_owned()));
        }
    }
    Ok(found)
}
fn wifi_list(rescan: &str) -> Result<Vec<Network>> {
    let raw = call(
        "nmcli",
        &[
            "-t",
            "-e",
            "no",
            "-f",
            "IN-USE,SSID,SECURITY",
            "dev",
            "wifi",
            "list",
            "--rescan",
            rescan,
        ],
        None,
    )?;
    Ok(networks(&raw, &profiles().unwrap_or_default()))
}
fn bt(args: &[&str]) -> Result<String> {
    let text = call("bluetoothctl", args, None)?;
    if let Some(msg) = text
        .lines()
        .find(|s| s.contains("Failed to") || s.contains("No default controller") || s.contains("not available"))
    {
        bail!("{msg}")
    }
    Ok(text)
}
fn devices(all: bool) -> Result<Vec<Device>> {
    let info = bt(&["show"])?;
    ensure!(
        info.contains("Powered: yes"),
        "Bluetooth is off or no adapter is available."
    );
    let paired = bt(&["devices", "Paired"])?;
    let connected = bt(&["devices", "Connected"])?;
    let all = if all { bt(&["devices"])? } else { paired.clone() };
    Ok(device_list(&all, &paired, &connected))
}
fn device_list(all: &str, paired: &str, connected: &str) -> Vec<Device> {
    let mut devices = vec![];
    for line in all.lines() {
        let Some((addr, label)) = line.strip_prefix("Device ").and_then(|s| s.split_once(' ')) else {
            continue;
        };
        if addr.len() != 17 || !addr.chars().all(|c| c == ':' || c.is_ascii_hexdigit()) {
            continue;
        }
        let paired = paired.contains(addr);
        // Strangers without a name only show their address. Nobody can pick
        // the right one from that.
        if !paired && label.replace('-', ":") == addr {
            continue;
        }
        devices.push(Device {
            addr: addr.into(),
            label: label.into(),
            paired,
            connected: connected.contains(addr),
        });
    }
    // Tell two of the same kind apart by the end of their address.
    let labels: Vec<String> = devices.iter().map(|d| d.label.clone()).collect();
    for d in &mut devices {
        if labels.iter().filter(|l| **l == d.label).count() > 1 {
            d.label = format!("{} ({})", d.label, &d.addr[12..]);
        }
    }
    devices.sort_by_key(|d| (!d.connected, !d.paired));
    devices
}
/// One Bluetooth job at a time. A new request ends a running search early.
static BLUETOOTH: Mutex<()> = Mutex::new(());
static STOP_SEARCH: AtomicBool = AtomicBool::new(false);
fn search(emit: &dyn Fn(Response)) -> Result<()> {
    let _turn = BLUETOOTH.lock().unwrap_or_else(PoisonError::into_inner);
    emit(Response::Devices(devices(false)?));
    let mut scan = Command::new("bluetoothctl")
        .args(["--timeout", "12", "scan", "on"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("Starting bluetoothctl")?;
    let start = Instant::now();
    let mut shown = Instant::now();
    while start.elapsed() < Duration::from_secs(12) && !STOP_SEARCH.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(100));
        if shown.elapsed() > Duration::from_millis(1500) {
            shown = Instant::now();
            if let Ok(found) = devices(true) {
                emit(Response::Devices(found));
            }
        }
        if scan.try_wait()?.is_some() {
            break;
        }
    }
    let _ = scan.kill();
    let _ = scan.wait();
    Ok(())
}
fn bluetooth_job(work: impl FnOnce() -> Result<()>) -> Result<Response> {
    STOP_SEARCH.store(true, Ordering::Relaxed);
    let turn = BLUETOOTH.lock().unwrap_or_else(PoisonError::into_inner);
    STOP_SEARCH.store(false, Ordering::Relaxed);
    work()?;
    drop(turn);
    Ok(Response::Devices(devices(false)?))
}
const SINK: &str = "@DEFAULT_AUDIO_SINK@";
/// Outputs from `pactl list sinks`. A screen reports its own name in brackets.
fn outputs(raw: &str) -> Vec<Output> {
    let mut found: Vec<Output> = vec![];
    for line in raw.lines() {
        if let Some(name) = line.strip_prefix("\tName: ") {
            found.push(Output {
                name: name.into(),
                label: name.into(),
            });
        } else if let Some(text) = line.strip_prefix("\tDescription: ")
            && let Some(last) = found.last_mut()
        {
            last.label = match text.rsplit_once('[') {
                Some((_, screen)) if screen.trim_end_matches(']').trim() != "" => {
                    screen.trim_end_matches(']').trim().into()
                }
                _ => text.into(),
            };
        }
    }
    found
}
fn volume(raw: &str) -> Option<(i32, bool)> {
    let part: f32 = raw
        .lines()
        .find_map(|l| l.strip_prefix("Volume: "))?
        .split(' ')
        .next()?
        .parse()
        .ok()?;
    Some(((part * 100.).round() as i32, raw.contains("MUTED")))
}
fn sound() -> Result<Sound> {
    let (volume, muted) = volume(&call("wpctl", &["get-volume", SINK], None)?).context("No audio output")?;
    Ok(Sound {
        volume,
        muted,
        outputs: outputs(&call("pactl", &["list", "sinks"], None)?),
        current: call("pactl", &["get-default-sink"], None)?.trim().into(),
    })
}
/// Addresses from `ip -o -4 addr show scope global`.
fn addresses(raw: &str) -> String {
    let all = raw.lines().filter_map(|l| {
        let mut words = l.split_whitespace().skip_while(|w| *w != "inet");
        words.nth(1)?.split('/').next()
    });
    all.collect::<Vec<_>>().join(", ")
}
/// Free and total space of the disk with this folder.
fn space(path: &Path) -> Result<String> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: statvfs only writes to the struct it is given, which may start as zeros.
    let disk = unsafe {
        let mut disk: libc::statvfs = std::mem::zeroed();
        ensure!(libc::statvfs(path.as_ptr(), &mut disk) == 0, "Cannot read the disk");
        disk
    };
    let gb = |blocks: u64| (blocks as f64 * disk.f_frsize as f64 / 1e9).round();
    Ok(format!("{} GB of {} GB", gb(disk.f_bavail), gb(disk.f_blocks)))
}
/// While one sound change is applied, only the newest volume has to wait.
/// Returns the job to run now and one that was taken from the queue after it.
pub fn latest(
    first: (Task, u64),
    rx: &mpsc::Receiver<(Task, u64)>,
    dropped: impl Fn((Task, u64)),
) -> ((Task, u64), Option<(Task, u64)>) {
    let mut now = first;
    while matches!(now.0, Task::Volume(..)) {
        match rx.try_recv() {
            Ok(next) if matches!(next.0, Task::Volume(..)) => dropped(std::mem::replace(&mut now, next)),
            Ok(other) => return (now, Some(other)),
            Err(_) => break,
        }
    }
    (now, None)
}
/// `emit` passes on early results. The returned one is final.
pub fn run(task: Task, pass: Option<String>, emit: &dyn Fn(Response)) -> Result<Response> {
    use Response::*;
    use Task::*;
    match task {
        Wifi(Look::Peek) => Ok(Networks(wifi_list("no")?)),
        Wifi(look) => {
            if let Ok(known) = wifi_list("no")
                && !known.is_empty()
            {
                emit(Networks(known));
            }
            let nets = if look == Look::Scan {
                // Too many scans in a row are refused. Take what is there then.
                wifi_list("yes").or_else(|_| wifi_list("auto"))?
            } else {
                wifi_list("auto")?
            };
            ensure!(!nets.is_empty(), "No networks found. Check Wi-Fi and the adapter.");
            Ok(Networks(nets))
        }
        Join(net) => {
            ensure!(
                !net.ssid.starts_with('-') && !net.ssid.contains(['\r', '\n']),
                "Unsupported network name"
            );
            let base = ["--ask", "--wait", "30", "device", "wifi", "connect", &net.ssid];
            if let Some(password) = pass.as_deref() {
                ensure!(!password.is_empty(), "Enter a Wi-Fi password.");
                // An old profile can silently override --ask's stdin. Give this
                // attempt its own profile and leave existing profiles alone.
                // Keep it system-wide. A private one disconnects when the TV
                // session ends, taking SSH down exactly when it is needed.
                let id = std::fs::read_to_string("/proc/sys/kernel/random/uuid")?;
                let profile = format!("Rustron {}", id.trim());
                let mut args = base.to_vec();
                args.extend(["name", &profile]);
                if let Err(error) = call("nmcli", &args, Some(password)) {
                    // Only remove the temporary profile named for this attempt.
                    let _ = call("nmcli", &["--wait", "4", "connection", "delete", "id", &profile], None);
                    return Err(error);
                }
                let _ = call(
                    "nmcli",
                    &[
                        "connection",
                        "modify",
                        "id",
                        &profile,
                        "connection.id",
                        &format!("TV · {}", net.ssid),
                    ],
                    None,
                );
            } else {
                call("nmcli", &base, None)?;
            }
            Ok(Joined(net.ssid, wifi_list("no")?))
        }
        Use(net) => {
            let id = net.saved.first().context("This network is not saved.")?;
            call("nmcli", &["--wait", "30", "connection", "up", "uuid", id], None)
                .context("Could not connect. If the password changed, forget the network and join it again")?;
            Ok(Joined(net.ssid, wifi_list("no")?))
        }
        Forget(net) => {
            for id in &net.saved {
                call("nmcli", &["--wait", "10", "connection", "delete", "uuid", id], None)?;
            }
            Ok(Networks(wifi_list("no")?))
        }
        Bluetooth(Look::Scan) => {
            search(emit)?;
            Ok(Devices(devices(true)?))
        }
        Bluetooth(_) => Ok(Devices(devices(false)?)),
        Pair(d) => bluetooth_job(|| {
            ensure!(!d.paired, "This device is already paired.");
            bt(&["--agent", "NoInputNoOutput", "--timeout", "25", "pair", &d.addr])?;
            ensure!(
                bt(&["info", &d.addr])?.contains("Paired: yes"),
                "Pairing failed. Put the device in pairing mode and try again."
            );
            bt(&["trust", &d.addr])?;
            if !bt(&["info", &d.addr])?.contains("Connected: yes") {
                bt(&["connect", &d.addr])?;
            }
            Ok(())
        }),
        Connect(d) => bluetooth_job(|| bt(&["connect", &d.addr]).map(drop)),
        Disconnect(d) => bluetooth_job(|| bt(&["disconnect", &d.addr]).map(drop)),
        Remove(d) => bluetooth_job(|| bt(&["remove", &d.addr]).map(drop)),
        Task::Sound => Ok(Response::Sound(sound()?)),
        Volume(level, muted) => {
            let level = format!("{:.2}", level.clamp(0, 100) as f32 / 100.);
            call("wpctl", &["set-volume", SINK, &level], None)?;
            call("wpctl", &["set-mute", SINK, if muted { "1" } else { "0" }], None)?;
            Ok(Done)
        }
        SetOutput(name) => {
            call("pactl", &["set-default-sink", &name], None)?;
            // Every output has its own volume.
            Ok(Response::Sound(sound()?))
        }
        Task::About(root) => Ok(Response::About(self::About {
            address: addresses(
                &call("ip", &["-o", "-4", "addr", "show", "scope", "global"], None).unwrap_or_default(),
            ),
            space: space(&root).unwrap_or("Unknown".into()),
        })),
        Power(op) => {
            call("systemctl", &[op], None)?;
            Ok(Done)
        }
    }
}
#[test]
fn wifi_names_are_data() {
    let v = networks(
        ":House:5G:WPA2\n*:House:5G:WPA2\n:Guest:\n:Guest:\n::WPA2",
        &[("id-1".into(), "House:5G".into()), ("id-2".into(), "Elsewhere".into())],
    );
    assert_eq!(v.len(), 2);
    assert_eq!(v[0].ssid, "House:5G");
    assert!(v[0].active);
    assert_eq!(v[0].saved, ["id-1"]);
    assert!(v[1].saved.is_empty());
    assert!(v[1].security.is_empty());
}

// The image installs Dolphin's SDL template. Seed it once, only in the TV session.
// Use Dolphin's own first-run behavior when no gamepad or template is available.
pub fn seed_dolphin(pad: &str) -> Result<()> {
    use std::{
        env, fs,
        path::{Path, PathBuf},
    };
    let template = Path::new("/usr/share/dolphin-emu/Sys/Profiles/GCPad/SDL Gamepad.ini");
    if !template.is_file() || pad.contains(['\n', '\r']) || pad.is_empty() {
        return Ok(());
    }
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(".config"));
    let dir = base.join("dolphin-emu");
    let target = dir.join("GCPadNew.ini");
    if target.try_exists()? {
        return Ok(());
    }
    let data = fs::read_to_string(template)?;
    ensure!(data.starts_with("[Profile]"), "Unrecognized Dolphin profile.");
    fs::create_dir_all(dir)?;
    let mut file = fs::File::create_new(target)?;
    write!(
        file,
        "{}",
        data.replacen("[Profile]", &format!("[GCPad1]\nDevice = SDL/0/{pad}"), 1)
    )?;
    Ok(())
}

#[test]
fn wifi_errors_never_echo_input() {
    let denied = wifi_error(Some(4), b"not authorized: test-secret");
    assert!(denied.contains("permission") && !denied.contains("test-secret"));
    assert!(wifi_error(Some(3), b"").contains("timed out"));
    assert!(wifi_error(Some(4), b"Secrets were required").contains("authentication"));
}

#[test]
fn outputs_use_the_name_of_the_screen() {
    let v = outputs(
        "Sink #73\n\tState: SUSPENDED\n\tName: alsa.hdmi\n\tDescription: Radeon Digital Stereo (HDMI) [LG TV]\n\
         \tProperties:\n\t\tdevice.description = \"no\"\nSink #74\n\tName: usb\n\tDescription: USB Headset\n",
    );
    assert_eq!(v.len(), 2);
    assert_eq!((v[0].name.as_str(), v[0].label.as_str()), ("alsa.hdmi", "LG TV"));
    assert_eq!(v[1].label, "USB Headset");
    assert_eq!(volume("Volume: 0.65\n"), Some((65, false)));
    assert_eq!(volume("Volume: 0.29 [MUTED]\n"), Some((29, true)));
}
#[test]
fn nameless_strangers_are_left_out() {
    let all = "Device 11:22:33:44:55:66 11-22-33-44-55-66\nDevice AA:22:33:44:55:66 Pad\nDevice BB:22:33:44:55:66 BB-22-33-44-55-66\nnoise";
    let v = device_list(all, "Device BB:22:33:44:55:66 x", "");
    assert_eq!(v.iter().map(|d| &d.addr[..2]).collect::<Vec<_>>(), ["BB", "AA"]);
}
#[test]
fn only_the_newest_volume_is_applied() {
    let (tx, rx) = mpsc::channel();
    for task in [
        Task::Volume(20, false),
        Task::Volume(25, false),
        Task::Sound,
        Task::Volume(30, false),
    ] {
        tx.send((task, 0)).unwrap();
    }
    let dropped = std::cell::Cell::new(0);
    let (now, next) = latest((Task::Volume(15, false), 0), &rx, |_| dropped.set(dropped.get() + 1));
    assert!(matches!(now.0, Task::Volume(25, false)) && matches!(next, Some((Task::Sound, _))));
    assert_eq!(dropped.get(), 2);
}
#[test]
fn twins_show_their_address_and_the_console_its_own() {
    let all = "Device AA:22:33:44:55:01 Pad\nDevice AA:22:33:44:55:02 Pad\nDevice AA:22:33:44:55:03 Phone";
    let labels: Vec<_> = device_list(all, "", "").into_iter().map(|d| d.label).collect();
    assert_eq!(labels, ["Pad (55:01)", "Pad (55:02)", "Phone"]);
    let raw = "2: wlan0    inet 192.168.1.20/24 brd 192.168.1.255 scope global dynamic wlan0\\ valid_lft 1sec\n\
               3: eth0    inet 10.0.0.2/8 scope global eth0\n";
    assert_eq!(addresses(raw), "192.168.1.20, 10.0.0.2");
    assert!(space(Path::new("/")).unwrap().contains(" GB of "));
}
