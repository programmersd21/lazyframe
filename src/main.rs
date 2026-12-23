#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

// lazyframe: single-binary tui for everyday ffmpeg work.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use ratatui::crossterm::event::{self as ct_event, DisableMouseCapture, EnableMouseCapture, Event};
use ratatui::crossterm::execute;
use ratatui_image::picker::Picker;

use lazyframe::app::App;
use lazyframe::config::Config;
use lazyframe::event::map_key;
use lazyframe::ffmpeg::hwaccel::Capabilities;
use lazyframe::ffmpeg::probe::probe_file;
use lazyframe::ffmpeg::quote::join_argv;
use lazyframe::media::keyframes::spawn_keyframe_scan;
use lazyframe::media::preview::PreviewWorker;
use lazyframe::media::waveform::spawn_waveform_scan;
use lazyframe::ui;

const USAGE: &str = "\
usage: lazyframe [options] <file>

  --print-cmd    print the resolved command(s) and exit, no tui
  --no-preview   disable frame preview and waveform
  --config <p>   use this config file
  -h, --help     show this help
  -V, --version  show version";

struct Cli {
    print_cmd: bool,
    no_preview: bool,
    config_path: Option<PathBuf>,
    file: PathBuf,
}

fn parse_cli(args: impl IntoIterator<Item = String>) -> Result<Option<Cli>, String> {
    let mut print_cmd = false;
    let mut no_preview = false;
    let mut config_path: Option<PathBuf> = None;
    let mut file: Option<PathBuf> = None;

    let mut it = args.into_iter().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("lazyframe {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "--print-cmd" => print_cmd = true,
            "--no-preview" => no_preview = true,
            "--config" => {
                let p = it
                    .next()
                    .ok_or_else(|| "missing path after --config".to_string())?;
                config_path = Some(PathBuf::from(p));
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown flag: {other}"));
            }
            other => {
                if file.is_some() {
                    return Err("expected a single input file".into());
                }
                file = Some(PathBuf::from(other));
            }
        }
    }

    let Some(file) = file else {
        return Err(USAGE.to_string());
    };

    Ok(Some(Cli {
        print_cmd,
        no_preview,
        config_path,
        file,
    }))
}

fn main() -> ExitCode {
    let cli = match parse_cli(std::env::args()) {
        Ok(Some(c)) => c,
        Ok(None) => return ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("{msg}");
            return ExitCode::from(2);
        }
    };

    let explicit_cfg = cli.config_path.is_some();
    let cfg_path = cli.config_path.or_else(Config::default_path);
    let (config, warnings) = Config::load_from_path(cfg_path.as_deref());
    if explicit_cfg
        && let Some(ref p) = cfg_path
        && !p.exists()
    {
        eprintln!("config: file not found: {}", p.display());
    }
    for w in warnings {
        eprintln!("{w}");
    }

    let caps = match Capabilities::detect() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };

    let meta = match probe_file(&cli.file) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };

    let mut app = App::new(cli.file.clone(), meta, caps, config);

    if cli.print_cmd {
        for cmd in &app.commands {
            println!("{}", join_argv(&cmd.argv));
        }
        return ExitCode::SUCCESS;
    }

    // query image protocol before entering raw mode / alternate screen so replies do not leak into input.
    if !cli.no_preview && !app.meta.is_audio_only() {
        let picker = match app.config.image_protocol.as_str() {
            "halfblock" | "halfblocks" => Picker::halfblocks(),
            "auto" | "kitty" | "sixel" | "iterm2" => {
                let res = Picker::from_query_stdio();
                match res {
                    Ok(p) => p,
                    Err(_) => Picker::halfblocks(),
                }
            }
            other => {
                eprintln!("config: unknown ui.image_protocol `{other}`, using auto detection");
                let res = Picker::from_query_stdio();
                match res {
                    Ok(p) => p,
                    Err(_) => Picker::halfblocks(),
                }
            }
        };
        app.picker = Some(picker);
        app.preview_worker = Some(PreviewWorker::spawn(
            cli.file.clone(),
            app.meta.width,
            app.meta.height,
        ));
        // filmstrip worker starts idle; samples are only requested after `f` in the timeline.
        app.filmstrip_worker = Some(lazyframe::media::filmstrip::FilmstripWorker::spawn(
            cli.file.clone(),
        ));
        app.kf_rx = Some(spawn_keyframe_scan(cli.file.clone()));
        app.request_preview_now();
    } else if !app.meta.is_audio_only() {
        app.kf_rx = Some(spawn_keyframe_scan(cli.file.clone()));
    }

    if !cli.no_preview && app.meta.has_audio() {
        app.waveform_rx = Some(spawn_waveform_scan(cli.file.clone(), app.meta.duration_sec));
    }

    // install panic hook that restores the terminal before printing the panic payload.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(std::io::stdout(), DisableMouseCapture);
        ratatui::restore();
        default_hook(info);
    }));

    let mut terminal = ratatui::init();
    let _ = execute!(std::io::stdout(), EnableMouseCapture);
    let res = run_loop(&mut terminal, &mut app);
    app.stop_playback();
    let _ = execute!(std::io::stdout(), DisableMouseCapture);
    ratatui::restore();

    if let Some(ref cmd) = app.stderr_on_exit {
        if cmd.contains("Cannot read") {
            eprintln!(
                "ERROR: Cannot read 'clipboard' (this model does not support image input). Please copy the command manually."
            );
        } else {
            eprintln!("{cmd}");
        }
    }

    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("runtime error: {e}");
            ExitCode::from(1)
        }
    }
}

fn run_loop(terminal: &mut ratatui::DefaultTerminal, app: &mut App) -> std::io::Result<()> {
    while !app.should_quit {
        if app.dirty || app.effects.is_running() {
            terminal.draw(|f| ui::draw(f, app))?;
            app.dirty = false;
        }

        if ct_event::poll(Duration::from_millis(16))? {
            match ct_event::read()? {
                Event::Key(key) => {
                    if let Some(action) = map_key(
                        key,
                        app.focus,
                        app.settings.crop.is_some(),
                        lazyframe::event::ModalState {
                            editing: app.editing,
                            help_open: app.help_open || app.show_stderr,
                            command_open: app.command_open,
                            prompt_active: app.prompt.is_some(),
                            profile_picker_open: app.profile_picker_open,
                        },
                    ) {
                        app.handle_action(action);
                    }
                }
                Event::Mouse(mouse) => {
                    app.handle_mouse(mouse);
                }
                Event::Resize(_, _) => {
                    app.dirty = true;
                }
                _ => {}
            }
        }
        app.tick();
    }
    Ok(())
}
