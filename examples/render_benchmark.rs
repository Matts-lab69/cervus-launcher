//! Native-render timing probe using the production UI runtime and media pipeline.
use cervus_launcher::ui::{controller_worker::ControllerCommand, runtime::UiRuntime, MainWindow};
use slint::{ComponentHandle, Model};
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn argument(name: &str, default: &str) -> String {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == name {
            return args.next().unwrap_or_else(|| default.into());
        }
    }
    default.into()
}

fn emit(event: &str, started: Instant, fields: &str) {
    println!(
        "{{\"event\":\"{event}\",\"elapsed_ms\":{:.3}{fields}}}",
        started.elapsed().as_secs_f64() * 1000.0
    );
    let _ = std::io::stdout().flush();
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let count: usize = argument("--game-count", "0").parse()?;
    let timeout: u64 = argument("--timeout", "30").parse()?;
    if ![0, 50, 500].contains(&count) {
        return Err("--game-count must be 0, 50, or 500".into());
    }
    let started = Instant::now();
    let ui = MainWindow::new()?;
    let title = argument("--title", "Cervus");
    if title != "Cervus" {
        return Err("--title is fixed by the production UI and must be Cervus".into());
    }
    ui.set_loading(true);
    ui.set_benchmark_marker_enabled(true);
    ui.set_benchmark_expected_count(count as i32);
    let range = Arc::new(Mutex::new((0i32, 7i32)));
    let render_range = range.clone();
    let root = ui.as_weak();
    let started_for_render = started;
    let mut model_ready_emitted = false;
    let mut useful_emitted = false;
    let mut thumbnails_emitted = false;
    let notifier = ui.window().set_rendering_notifier(move |state, _| {
        if !matches!(state, slint::RenderingState::AfterRendering) {
            return;
        }
        let Some(ui) = root.upgrade() else {
            return;
        };
        let games = ui.get_games();
        let model_ready = !ui.get_loading() && games.row_count() == count;
        if model_ready && !model_ready_emitted {
            model_ready_emitted = true;
            emit(
                "model_ready",
                started_for_render,
                &format!(",\"game_count\":{count}"),
            );
        }
        if model_ready && !useful_emitted {
            useful_emitted = true;
            emit("after_rendering_useful", started_for_render, "");
        }
        if model_ready && !thumbnails_emitted {
            let (first, last) = *render_range
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let first = first.max(0) as usize;
            let end = if last < first as i32 || last < 0 {
                first.min(games.row_count())
            } else {
                (last as usize).saturating_add(1).min(games.row_count())
            };
            let covers_ready = (first.min(end)..end).all(|index| {
                games
                    .row_data(index)
                    .is_some_and(|row| row.cover.size().width > 0 && row.cover.size().height > 0)
            });
            if covers_ready {
                thumbnails_emitted = true;
                emit(
                    "visible_thumbnails_ready",
                    started_for_render,
                    &format!(
                        ",\"first\":{first},\"end\":{end},\"covered_rows\":{}",
                        end.saturating_sub(first.min(end))
                    ),
                );
            }
        }
    });
    if let Err(error) = notifier {
        emit(
            "notifier_unsupported",
            started,
            &format!(",\"reason\":\"{error:?}\""),
        );
        return Ok(());
    }
    let runtime = UiRuntime::start(ui.as_weak()).map_err(std::io::Error::other)?;
    let sender = runtime.sender();
    let range_changed = range.clone();
    ui.on_visible_range_changed(move |first, last| {
        let _ = sender.send(ControllerCommand::VisibleRange { first, last });
        *range_changed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = (first, last);
    });
    ui.window().on_close_requested(move || {
        emit("close_requested", started, "");
        let _ = slint::quit_event_loop();
        slint::CloseRequestResponse::HideWindow
    });
    ui.show()?;
    emit("window_ready", started, "");
    // The observer requests a clean exit only after retaining visible-frame evidence.
    std::thread::Builder::new()
        .name("benchmark-finish".into())
        .spawn(|| {
            let mut command = String::new();
            if std::io::stdin().read_line(&mut command).is_ok() && command.trim() == "finish" {
                let _ = slint::invoke_from_event_loop(|| {
                    let _ = slint::quit_event_loop();
                });
            }
        })?;
    let timeout_root = ui.as_weak();
    slint::Timer::single_shot(Duration::from_secs(timeout), move || {
        if let Some(ui) = timeout_root.upgrade() {
            let _ = ui.hide();
        }
        let _ = slint::quit_event_loop();
    });
    ui.run()?;
    runtime.shutdown();
    Ok(())
}
