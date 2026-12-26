#[cfg(target_os = "linux")]
pub(crate) fn made_up() -> (tempfile::TempDir, crate::App) {
    use crate::App;
    use rimstack_core::base::program;
    use rimstack_core::rimworld::paths::Overrides;
    use std::time::Duration;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools");
    let fx = root.join("fx");
    let run = |script: &str, args: &[&std::path::Path]| {
        let mut command = program::command(tools.join(script));
        command.args(args);
        let done = crate::jobs::waiting_here(|| {
            program::run(&mut command, Duration::from_secs(60)).unwrap()
        });
        assert!(
            done.status.success(),
            "{script}: {}",
            String::from_utf8_lossy(&done.stderr)
        );
    };
    run("fixture-game.sh", &[&fx]);
    run("fixture-downloads.sh", &[&fx, &root.join("data/RimStack")]);
    let given = Overrides {
        game: Some(fx.join("game")),
        config: Some(fx.join("config")),
        workshop: Some(fx.join(format!(
            "steam/workshop/content/{}",
            rimstack_core::rimworld::paths::APP_ID
        ))),
    };
    let app = App::new(
        root.join("home"),
        &root.join("settings"),
        &root.join("data"),
        given,
    );
    // As `just shot-fx` writes it: the first run is behind, as on an install in use.
    app.keep_setting("setupDone", "yes").unwrap();
    (tmp, app)
}

/// The platform's text system, made once for every test: a platform made per test leaves its
/// sixteen worker threads behind, 4,700 threads by the end of a run (2026-11-12).
pub(crate) fn text_system() -> std::sync::Arc<dyn gpui::PlatformTextSystem> {
    static MADE: std::sync::OnceLock<std::sync::Arc<dyn gpui::PlatformTextSystem>> =
        std::sync::OnceLock::new();
    MADE.get_or_init(|| gpui_platform::current_platform(true).text_system())
        .clone()
}

/// One step of a test waiting on the made-up install: the window's waits move on by as much as
/// the `App`'s own threads are given.
#[cfg(target_os = "linux")]
pub(crate) fn step(cx: &gpui::HeadlessAppContext) {
    const STEP: std::time::Duration = std::time::Duration::from_millis(10);
    cx.advance_clock(STEP);
    cx.run_until_parked();
    std::thread::sleep(STEP);
}

/// Into the made-up install under `root`: three active mods sharing a rocket of two sizes,
/// one of them from its pack; two sharing a dog's sides and a mask; the game at 1.7 with its
/// own rocket in its pack. `App::rescan` reads them.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn with_conflicts(root: &std::path::Path) {
    use image::{Rgba, RgbaImage};
    let mods = root.join("fx/game/Mods");
    let picture = |at: std::path::PathBuf, side: u32, tint: u8| {
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        RgbaImage::from_fn(side, side, |x, y| {
            Rgba([tint, (x * 3) as u8, (y * 3) as u8, 255])
        })
        .save(at)
        .unwrap();
    };
    let rocket = "Textures/Things/Item/Rocket.png";
    picture(mods.join("fixture-035").join(rocket), 64, 200);
    picture(mods.join("fixture-036").join(rocket), 128, 90);
    picture(mods.join("fixture-038").join(rocket), 64, 20);
    for side in ["north", "east", "south", "southm"] {
        let dog = format!("Textures/Things/Pawn/Dog_{side}.png");
        picture(mods.join("fixture-035").join(&dog), 64, 140);
        picture(mods.join("fixture-038").join(&dog), 64, 60);
    }
    let dds = |side: u32, tint: u8| {
        let mut bytes = vec![0u8; 148];
        bytes[..4].copy_from_slice(b"DDS ");
        bytes[12..16].copy_from_slice(&side.to_le_bytes());
        bytes[16..20].copy_from_slice(&side.to_le_bytes());
        bytes[84..88].copy_from_slice(b"DX10");
        bytes[128..132].copy_from_slice(&28u32.to_le_bytes());
        bytes.extend((0..side * side).flat_map(|_| [tint, tint, 255 - tint, 255]));
        bytes
    };
    let packed = dds(64, 120);
    crate::workspace::textures::game::pack(
        &mods.join("fixture-036/Assets.zip"),
        &[("Textures/Things/Item/Rocket.png.dds", &packed)],
    );
    let game = dds(32, 230);
    crate::workspace::textures::game::pack(
        &root.join("fx/game/Assets.zip"),
        &[("Resources/Textures/Things/Item/Rocket.png.dds", &game)],
    );
    std::fs::write(root.join("fx/game/Version.txt"), "1.7.5028 rev1100").unwrap();
}
