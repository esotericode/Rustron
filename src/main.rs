mod app;
mod boost;
mod canvas;
mod game;
mod gpu;
mod host;
mod input;
mod keyboard;
mod library;
mod motion;
mod search;
mod settings;
mod shell;
mod sound;
mod terminal;
#[cfg(test)]
mod tests;
mod text;
mod ui;
mod work;
use anyhow::{Context, Result, bail};
use app::{App, Key};
use library::Profiles;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

const HELP: &str = "rustron-next [--roms DIR] [--profiles DIR] [--state FILE] [--fullscreen] [--appliance]
             [--demo] [--capture FILE [--size WxH] [--keys KEYS]] [--frames N]
Arrows / D-pad      Browse titles and switch systems. Hold to glide
Enter / South       Play or select
Esc / East          Back
M / Start           Settings
/ or F / View       Search all games
PgUp PgDn / LB RB   Jump to the previous or next letter
Y / North           Favorite
S / Right stick     A random game
R / West            Look for new games
LB+RB+View+Menu     Hold to leave a game or the terminal and return here
Shift+Esc           Leave the terminal
Mouse               Click to select, wheel to browse, right-click to go back
F11 / F10           Toggle fullscreen / quit a desktop session
--demo uses sample names only and disables external actions.
--appliance enables the power commands for the TV session.
--capture draws one picture to a PNG file, after pressing KEYS such as
  \"down,down,menu\". --frames draws N frames as fast as the screen allows and exits.";

fn default_profiles() -> PathBuf {
    let bin = env::current_exe().unwrap_or_default();
    [
        bin.parent().unwrap_or(Path::new(".")).join("profiles"),
        // Changes made for TV Console keep working.
        "/etc/rustron-next".into(),
        "/etc/tv-console".into(),
        "/usr/share/rustron-next/profiles".into(),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("profiles"),
    ]
    .into_iter()
    .find(|p| p.join("systems.d").is_dir())
    .unwrap_or_else(|| "/usr/share/rustron-next/profiles".into())
}
fn key(name: &str) -> Result<Key> {
    Ok(match name {
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "accept" => Key::Accept,
        "back" => Key::Back,
        "menu" => Key::Menu,
        "favorite" => Key::Fav,
        "view" => Key::View,
        "next" => Key::NextLetter,
        "previous" => Key::PrevLetter,
        "older" => Key::ScrollUp,
        "leave" => Key::Leave,
        _ => bail!("Unknown key {name}"),
    })
}
fn main() -> Result<()> {
    let home = env::var_os("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from);
    let mut state = env::var_os("XDG_STATE_HOME")
        .map_or_else(|| home.join(".local/state"), PathBuf::from)
        .join("rustron-next/state.toml");
    let mut root = PathBuf::from("/games/roms");
    let mut profiles = default_profiles();
    let (mut demo, mut full, mut appliance) = (false, false, false);
    let (mut capture, mut keys, mut size, mut frames) = (None, String::new(), (1920, 1080), None);
    let mut args = env::args().skip(1);
    while let Some(k) = args.next() {
        let mut value = || args.next().with_context(|| format!("{k} needs a value"));
        match k.as_str() {
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(());
            }
            "--version" => {
                println!("rustron-next {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "--demo" => demo = true,
            "--fullscreen" => full = true,
            "--appliance" => (appliance, full) = (true, true),
            "--roms" => root = value()?.into(),
            "--profiles" => profiles = value()?.into(),
            "--state" => state = value()?.into(),
            "--capture" => capture = Some(PathBuf::from(value()?)),
            "--keys" => keys = value()?,
            "--frames" => frames = Some(value()?.parse()?),
            "--size" => {
                let text = value()?;
                let (w, h) = text.split_once('x').context("--size needs WxH")?;
                size = (w.parse()?, h.parse()?);
            }
            _ => bail!("Unknown option {k}\n{HELP}"),
        }
    }
    let profiles = Profiles::load(&profiles)?;
    let mut app = App::new(profiles, std::path::absolute(root)?, state, demo, appliance && !demo)?;
    if app.appliance {
        app.desktop = env::var_os("RUSTRON_DESKTOP").map(PathBuf::from);
    }
    match capture {
        None => {
            let script = keys.split(',').filter(|k| !k.is_empty()).map(key);
            shell::run(app, full, frames, script.collect::<Result<_>>()?)
        }
        Some(file) => {
            if !demo {
                app.load_shelves(app.profiles.scan(&app.root, false).shelves);
            }
            draw_file(&mut app, &file, &keys, size)
        }
    }
}
/// Draw one picture without a window.
fn draw_file(app: &mut App, file: &Path, keys: &str, (w, h): (u32, u32)) -> Result<()> {
    app.clock = "9:41 PM".into();
    app.update(5.);
    for name in keys.split(',').filter(|k| !k.is_empty()) {
        match name.split_once(':') {
            Some(("type", text)) => app.type_text(text),
            // Stop in the middle of a movement, in milliseconds.
            Some(("wait", ms)) => app.update(ms.parse::<f64>()? / 1000.),
            // Give a program in the terminal time to answer.
            Some(("sleep", ms)) => std::thread::sleep(std::time::Duration::from_millis(ms.parse()?)),
            Some(("pad", name)) => app.pads.push(app::Pad {
                name: name.into(),
                battery: Some((80, false)),
            }),
            _ => {
                app.handle(key(name)?);
            }
        }
        if !keys.contains("wait:") {
            app.update(5.);
        }
    }
    sdl3::hint::set("SDL_VIDEO_DRIVER", "offscreen");
    let sdl = sdl3::init()?;
    let _video = sdl.video()?;
    let [r, g, b, _] = ui::BACK.0;
    let mut gpu = gpu::Gpu::new(None, [r, g, b])?;
    let mut canvas = canvas::Canvas::new()?;
    canvas.begin(w, h);
    let veil = ui::draw(app, &mut canvas);
    let pixels = gpu.capture(&canvas, veil)?;
    let mut png = png::Encoder::new(fs::File::create(file)?, w, h);
    png.set_color(png::ColorType::Rgb);
    png.write_header()?.write_image_data(&pixels)?;
    Ok(())
}
