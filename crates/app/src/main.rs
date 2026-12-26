#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use rimstack_app::{App, STARTED, freed, jobs, ui, words};
use rimstack_core::said;
use std::sync::Arc;
use std::time::Instant;

/// Written where the desktop looks for them.
#[cfg(target_os = "linux")]
fn put_among_applications() {
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| Some(std::path::PathBuf::from(std::env::var_os("HOME")?).join(".local/share")));
    let (Some(home), Ok(exe)) = (home, std::env::current_exe()) else {
        return;
    };
    let Some(exe) =
        rimstack_core::kept::desktop::program_to_list(&exe, |name| std::env::var_os(name))
    else {
        return;
    };
    let entry = include_str!("../assets/rimstack.desktop");
    let icon = include_bytes!("../assets/rimstack.svg");
    match rimstack_core::kept::desktop::install(&home, &exe, entry, icon) {
        // KDE reads icons again on this signal; a running desktop holds them otherwise.
        Ok(true) => {
            let told = std::process::Command::new("dbus-send")
                .args(["--session", "--type=signal", "/KIconLoader"])
                .args(["org.kde.KIconLoader.iconChanged", "int32:0"])
                .status();
            if let Err(problem) = told {
                rimstack_core::problem!("icons changed, desktop not told: {problem}");
            }
        }
        Ok(false) => {}
        Err(problem) => rimstack_core::problem!("desktop entry: {problem}"),
    }
}

/// The value of `name` among the arguments, as `--steam-stay=90`, in seconds.
fn seconds(name: &str) -> Option<std::time::Duration> {
    let given = std::env::args().find_map(|a| a.strip_prefix(name)?.parse::<u64>().ok());
    given.map(std::time::Duration::from_secs)
}

/// `rimstack --steamworks=subscribe:1,2`; exits 0 when Steam took the requests, and says on the
/// standard output what came of them. `--steam-patience=` and `--steam-stay=` are how many
/// seconds Steam is given to be there, and to bring the mods.
fn steamworks(app: &App, request: &str) -> std::process::ExitCode {
    use rimstack_core::base::error::Error;
    use rimstack_core::rimworld::steamworks;
    let asked = steamworks::parse(request).ok_or_else(|| Error::refused("not a request"));
    let library = steamworks::library_of(&app.paths());
    let usual = steamworks::Patience::default();
    let patience = steamworks::Patience {
        to_start: seconds("--steam-patience=").unwrap_or(usual.to_start),
        to_stay: seconds("--steam-stay=").unwrap_or(usual.to_stay),
    };
    let done = asked.and_then(|(action, ids)| {
        let library =
            library.ok_or_else(|| Error::program(said!("Steam library for RimWorld not found")))?;
        steamworks::act(&library, action, &ids, patience, |id| {
            if action == steamworks::Action::Unsubscribe {
                println!("unsubscribed:{id}");
            }
        })
    });
    match done {
        Ok(visit) => {
            println!("{visit}");
            std::process::ExitCode::SUCCESS
        }
        Err(problem) => {
            eprintln!("{problem}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// `rimstack --pack-discord=<channel id>`, for a script that sets the modpack's Discord notes
/// up: exits 0 when Discord gave the channel to the bot token kept. With `--token-stdin` the
/// token is the first line of the standard input, and is kept with the channel once Discord
/// has taken it. What was found is said on the standard output, a problem on the error's.
fn pack_discord(app: &App, channel: &str) -> std::process::ExitCode {
    let given = std::env::args().any(|a| a == "--token-stdin").then(|| {
        let mut line = String::new();
        // A line that cannot be read is no token, and is refused as one.
        let _ = std::io::stdin().read_line(&mut line);
        line
    });
    match app.connect_discord(channel, given.as_deref()) {
        Ok(announcements) => {
            println!("The bot reads the channel; announcements in it: {announcements}");
            std::process::ExitCode::SUCCESS
        }
        Err(problem) => {
            eprintln!("{problem}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// `rimstack --keep-setting=autoUpdates=on`, given once for each setting, for a script that
/// installs RimStack: each is kept as Settings keeps it. Exits 0 when every one was kept; a
/// setting refused is said on the error's output.
fn keep_settings(app: &App, given: &[String]) -> std::process::ExitCode {
    let mut refused = false;
    for pair in given {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let (name, value) = (name.trim(), value.trim());
        match app.keep_setting(name, value) {
            Ok(()) => println!("{name}={value}"),
            Err(problem) => {
                eprintln!("{name}: {problem}");
                refused = true;
            }
        }
    }
    app.settle_writes();
    match refused {
        false => std::process::ExitCode::SUCCESS,
        true => std::process::ExitCode::FAILURE,
    }
}

/// A new build left in the data folder's `update` folder takes the place of this program,
/// which then starts it and ends: the code to end with. Windows only, where builds are left so;
/// never in the program a new build started, so that a build can never start itself again.
fn take_new_build(app: &App) -> Option<std::process::ExitCode> {
    use rimstack_core::base::dropped_build::{self, Taken};
    const STARTED_BY_UPDATE: &str = "RIMSTACK_STARTED_BY_UPDATE";
    if !cfg!(windows) || std::env::var_os(STARTED_BY_UPDATE).is_some() {
        return None;
    }
    let folder = dropped_build::folder(app.data_dir());
    let program = std::env::current_exe().ok()?;
    let running = option_env!("RIMSTACK_COMMIT").unwrap_or_default();
    match dropped_build::take(&folder, &program, running) {
        Ok(Taken::Nothing) => None,
        Ok(Taken::Running) => {
            rimstack_core::note!("the build left in {} is the one running", folder.display());
            None
        }
        Ok(Taken::Installed(build)) => {
            rimstack_core::note!(
                "build {} put in place of build {running} from {}",
                build.commit,
                folder.display()
            );
            let started = std::process::Command::new(&program)
                .args(std::env::args_os().skip(1))
                .env(STARTED_BY_UPDATE, &build.commit)
                .spawn();
            match started {
                Ok(_) => {
                    app.settle_writes();
                    Some(std::process::ExitCode::SUCCESS)
                }
                // The files are in place: the next start is the new build.
                Err(problem) => {
                    rimstack_core::problem!("build {} not started: {problem}", build.commit);
                    None
                }
            }
        }
        Err(problem) => {
            rimstack_core::problem!(
                "build left in {} not put in place: {problem}",
                folder.display()
            );
            None
        }
    }
}

/// Settings left in the data folder's `update` folder are kept, once, before anything reads
/// them.
fn take_new_settings(app: &App) {
    let folder = rimstack_core::base::dropped_build::folder(app.data_dir());
    for (name, value) in rimstack_core::base::dropped_build::take_settings(&folder) {
        match app.keep_setting(&name, &value) {
            Ok(()) => rimstack_core::note!("setting {name}={value} kept, as it was left"),
            Err(problem) => {
                rimstack_core::problem!("setting {name}={value} left, not kept: {problem}")
            }
        }
    }
}

fn main() -> std::process::ExitCode {
    freed::return_large_blocks();
    let steam_request =
        std::env::args().find_map(|a| a.strip_prefix("--steamworks=").map(String::from));
    // Before any thread is started, as changing the environment must be.
    if steam_request.is_some() {
        for (name, value) in rimstack_core::rimworld::steamworks::environment() {
            unsafe { std::env::set_var(name, value) };
        }
    }
    let app = Arc::new(App::from_environment());
    if let Some(request) = steam_request {
        return steamworks(&app, &request);
    }
    if let Some(channel) =
        std::env::args().find_map(|a| Some(a.strip_prefix("--pack-discord=")?.to_string()))
    {
        return pack_discord(&app, &channel);
    }
    let settings: Vec<String> = std::env::args()
        .filter_map(|a| Some(a.strip_prefix("--keep-setting=")?.to_string()))
        .collect();
    if !settings.is_empty() {
        return keep_settings(&app, &settings);
    }
    STARTED.get_or_init(Instant::now);
    if let Err(problem) = rimstack_core::base::diagnostics::start(&app.diagnostics_file()) {
        rimstack_core::problem!("{}: {problem}", app.diagnostics_file().display());
    }
    rimstack_core::base::diagnostics::record_panics();
    rimstack_core::note!(
        "RimStack {} started on {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS
    );
    // Before anything else runs: a new build left for this one replaces it now.
    if let Some(ended) = take_new_build(&app) {
        return ended;
    }
    take_new_settings(&app);
    // Before the mods are read: their problems are put in words as they are.
    words::show_in(words::Words::of(&app.speak()));
    if !std::env::args().any(|a| a == "--demo" || a == "--selftest") {
        // The window asks for the mods as soon as it is there: it waits for this too.
        app.order_before_reading();
        let early = app.clone();
        jobs::spawn("early read", move || {
            early.put_mods_in_order();
            early.community();
            early.library();
            if !std::env::args().any(|a| a.starts_with("--shot")) {
                early.refresh_databases();
            }
        });
    }
    #[cfg(target_os = "linux")]
    if !std::env::args().any(|a| a.starts_with("--shot")) {
        put_among_applications();
    }
    ui::run(app.clone(), ui::Options::from_args(std::env::args()));
    app.settle_writes();
    std::process::ExitCode::SUCCESS
}
