use crate::application::ports::{GameLauncher, RunningProcess};
use crate::domain::game::Game;
#[cfg(windows)]
use crate::domain::game::GameSource;
use crate::infra::errors::InfraError;
#[cfg(windows)]
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::{Child, Command, ExitStatus};

pub struct WindowsProcessLauncher;

#[cfg(windows)]
struct WarningProcess {
    inner: Box<dyn RunningProcess>,
    warning: String,
}

#[cfg(windows)]
impl RunningProcess for WarningProcess {
    fn try_wait(&mut self) -> Result<Option<ExitStatus>, InfraError> {
        self.inner.try_wait()
    }
    fn stop(&mut self) -> Result<(), InfraError> {
        self.inner.stop()
    }
    fn tracking_lost(&self) -> Option<String> {
        self.inner.tracking_lost()
    }
    fn is_started(&self) -> bool {
        self.inner.is_started()
    }
    fn tracked_elapsed(&self) -> Option<std::time::Duration> {
        self.inner.tracked_elapsed()
    }
    fn launch_warning(&self) -> Option<String> {
        Some(self.warning.clone())
    }
}

#[cfg(windows)]
struct ChildProcess {
    child: Child,
    job: Option<crate::infra::windows_job::ProcessJob>,
    started: std::time::Instant,
    shortcut: bool,
    tracking_error: Option<String>,
    launch_warning: Option<String>,
}

#[cfg(windows)]
impl RunningProcess for ChildProcess {
    fn try_wait(&mut self) -> Result<Option<ExitStatus>, InfraError> {
        let status = self
            .child
            .try_wait()
            .map_err(|error| InfraError::LaunchFailed(error.to_string()))?;
        if let Some(job) = &self.job {
            match job.active_processes() {
                Ok(count) if count > 0 => return Ok(None),
                Ok(_) => {}
                Err(error) if status.is_some() => {
                    tracing::warn!(operation = "job_tracking", error = %error, "Job query failed after root exit");
                    self.tracking_error = Some(
                        "No se pudo verificar la salida de todos los procesos del juego".into(),
                    );
                }
                Err(error) => return Err(error),
            }
        }
        if self.shortcut
            && status.is_some()
            && self.started.elapsed() < std::time::Duration::from_secs(2)
        {
            self.tracking_error = Some("El acceso directo terminó su proceso de despacho demasiado pronto; no se puede medir de forma fiable el tiempo de juego".into());
        }
        Ok(status)
    }

    fn tracking_lost(&self) -> Option<String> {
        self.tracking_error.clone()
    }

    fn launch_warning(&self) -> Option<String> {
        self.launch_warning.clone()
    }

    fn stop(&mut self) -> Result<(), InfraError> {
        #[cfg(windows)]
        {
            if let Some(job) = &self.job {
                job.terminate()?;
            } else if self
                .child
                .try_wait()
                .map_err(|error| InfraError::LaunchFailed(error.to_string()))?
                .is_none()
            {
                let pid = self.child.id().to_string();
                let output = Command::new(system_utility("taskkill.exe")?)
                    .args(["/PID", &pid, "/T", "/F"])
                    .output()
                    .map_err(|error| InfraError::LaunchFailed(error.to_string()))?;
                if !output.status.success() {
                    return Err(InfraError::LaunchFailed(
                        String::from_utf8_lossy(&output.stderr).into_owned(),
                    ));
                }
            }
            self.child
                .wait()
                .map_err(|error| InfraError::LaunchFailed(error.to_string()))?;
            Ok(())
        }
    }
}

#[cfg(windows)]
impl GameLauncher for WindowsProcessLauncher {
    fn launch(&self, game: &Game) -> Result<Box<dyn RunningProcess>, InfraError> {
        self.launch_with_cancel(
            game,
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        )
    }

    fn launch_with_cancel(
        &self,
        game: &Game,
        cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<Box<dyn RunningProcess>, InfraError> {
        tracing::info!(operation = "launch", game_id = %game.id, argument_count = game.args.len(), "Starting game launch");
        let launch_warning = if game.open_steam_before_launch {
            if let Err(warning) =
                crate::infra::steam_startup::ensure_started_cancelable(cancelled.clone())
            {
                if warning == "Inicio cancelado" {
                    return Err(InfraError::Unsupported(warning));
                }
                tracing::warn!(operation = "steam_startup", game_id = %game.id, warning, "Steam startup could not be confirmed; continuing game launch");
                Some(warning.to_string())
            } else {
                None
            }
        } else {
            None
        };
        if cancelled.load(std::sync::atomic::Ordering::Acquire) {
            return Err(InfraError::Unsupported("Inicio cancelado".into()));
        }
        if let GameSource::Steam { app_id } = &game.source {
            if *app_id == 0 {
                return Err(InfraError::Unsupported(
                    "El AppID de Steam debe ser numérico y distinto de cero".into(),
                ));
            }
            let process = Box::new(crate::infra::steam_process::launch(
                *app_id,
                &game.install_dir,
                game.executable
                    .is_file()
                    .then_some(game.executable.as_path()),
            )?);
            return Ok(match launch_warning {
                Some(warning) => Box::new(WarningProcess {
                    inner: process,
                    warning,
                }) as Box<dyn RunningProcess>,
                None => process as Box<dyn RunningProcess>,
            });
        }
        validate_executable(&game.executable)?;
        if game.args.iter().any(|argument| argument.contains('\0')) {
            return Err(InfraError::Unsupported(
                "Los argumentos no pueden contener NUL".into(),
            ));
        }
        let extension = game
            .executable
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let mut command = match extension.as_str() {
            "bat" | "cmd" => shell_dispatch(game, false)?,
            "lnk" => shell_dispatch(game, true)?,
            _ => {
                let mut native = Command::new(&game.executable);
                native.args(&game.args);
                #[cfg(windows)]
                native.envs(&game.environment);
                native
            }
        };
        if extension == "exe"
            && game.platform == crate::domain::game::Platform::Native
            && !matches!(game.source, GameSource::Steam { .. })
        {
            use std::os::windows::process::CommandExt;
            let class = match game.process_priority {
                crate::domain::game::ProcessPriority::Normal => 0x0000_0020,
                crate::domain::game::ProcessPriority::Low => 0x0000_4000,
                crate::domain::game::ProcessPriority::High => 0x0000_0080,
            };
            command.creation_flags(class);
        }
        let working_dir = game
            .working_dir
            .as_deref()
            .or_else(|| game.executable.parent());
        if let Some(directory) = working_dir {
            command.current_dir(directory);
        }
        if cancelled.load(std::sync::atomic::Ordering::Acquire) {
            return Err(InfraError::Unsupported("Inicio cancelado".into()));
        }
        let child = command.spawn().map_err(|error| {
            let probable_cause = match error.raw_os_error() {
                Some(2 | 3) => "executable or working directory missing",
                Some(5 | 740) => "access denied or elevation required; security software may also block execution",
                _ => "inspect Windows error and launch configuration",
            };
            tracing::error!(operation = "launch", game_id = %game.id, executable = %game.executable.display(), working_directory = ?working_dir, argument_count = game.args.len(), windows_error = ?error.raw_os_error(), error = %error, probable_cause, "Game launch failed");
            InfraError::ProcessSpawn {
                program: game.executable.display().to_string(),
                message: error.to_string(),
            }
        })?;
        // Assignment follows CreateProcess via std::process::Command. A short race is accepted
        // for the personal, non-adversarial threat model; hostile child processes are out of scope.
        let (job, tracking_error) = match crate::infra::windows_job::ProcessJob::assign(&child) {
            Ok(job) => (Some(job), None),
            Err(error) => {
                tracing::warn!(operation = "job_tracking", error = %error, "Job assignment failed; tracking root process only");
                (
                    None,
                    Some("No se pudo seguir el árbol completo de procesos".into()),
                )
            }
        };
        let launch_warning = match (&launch_warning, &tracking_error) {
            (Some(first), Some(second)) => Some(format!("{first}; {second}")),
            (Some(warning), None) | (None, Some(warning)) => Some(warning.clone()),
            (None, None) => None,
        };
        tracing::info!(operation = "launch", game_id = %game.id, process_id = child.id(), "Game process started");
        Ok(Box::new(ChildProcess {
            child,
            job,
            started: std::time::Instant::now(),
            shortcut: extension == "lnk",
            tracking_error,
            launch_warning,
        }))
    }
}

#[cfg(not(windows))]
impl GameLauncher for WindowsProcessLauncher {
    fn launch(&self, _game: &Game) -> Result<Box<dyn RunningProcess>, InfraError> {
        Err(InfraError::Unsupported(
            "El lanzamiento de procesos solo está disponible en Windows".into(),
        ))
    }
}

#[cfg(windows)]
fn validate_executable(path: &Path) -> Result<(), InfraError> {
    if path.as_os_str().is_empty() {
        return Err(InfraError::InvalidPath(path.to_path_buf()));
    }
    if !path.is_file() {
        return Err(InfraError::NotFound(path.display().to_string()));
    }
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !matches!(extension.as_str(), "exe" | "com" | "bat" | "cmd" | "lnk") {
        return Err(InfraError::Unsupported(format!(
            "Tipo de ejecutable no compatible: {}",
            path.display()
        )));
    }
    Ok(())
}

#[cfg(windows)]
fn system_utility(name: &str) -> Result<std::path::PathBuf, InfraError> {
    let root = std::env::var_os("SystemRoot").ok_or(InfraError::MissingEnvVar("SystemRoot"))?;
    Ok(PathBuf::from(root).join("System32").join(name))
}

#[cfg(windows)]
fn shell_dispatch(game: &Game, shortcut: bool) -> Result<Command, InfraError> {
    let shell = system_utility("cmd.exe")?;
    let mut values = vec![game.executable.to_string_lossy().into_owned()];
    values.extend(game.args.iter().cloned());
    for value in &values {
        reject_shell_input(value)?;
    }
    let quoted = values
        .iter()
        .map(|value| format!("\"{value}\""))
        .collect::<Vec<_>>()
        .join(" ");
    let line = if shortcut {
        format!("start \"\" /WAIT {quoted}")
    } else {
        quoted
    };
    let mut command = Command::new(shell);
    command.args(["/D", "/V:OFF", "/S", "/C"]);
    use std::os::windows::process::CommandExt;
    command.raw_arg(format!("\"{line}\""));
    Ok(command)
}

#[cfg(windows)]
fn reject_shell_input(value: &str) -> Result<(), InfraError> {
    if value.chars().any(|character| {
        matches!(
            character,
            '%' | '!' | '^' | '&' | '|' | '<' | '>' | '\r' | '\n' | '\0' | '"'
        )
    }) {
        return Err(InfraError::Unsupported(
            "La ruta o argumento contiene caracteres no seguros para un archivo por lotes".into(),
        ));
    }
    Ok(())
}
