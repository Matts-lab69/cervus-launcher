#![cfg_attr(all(not(debug_assertions), windows), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    let _tracing_guard = match cervus_launcher::diagnostics::initialize_tracing() {
        Ok(guard) => guard,
        Err(_) => {
            let _ = rfd::MessageDialog::new()
                .set_title("Cervus")
                .set_description("No se pudieron iniciar los registros. Comprueba los permisos de la carpeta de datos local.")
                .set_level(rfd::MessageLevel::Error)
                .show();
            return std::process::ExitCode::FAILURE;
        }
    };
    cervus_launcher::diagnostics::install_panic_hook();
    cervus_launcher::diagnostics::log_startup();
    match cervus_launcher::ui::app::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            let message =
                cervus_launcher::ui::copy::FATAL_MESSAGE.replace("{error}", &error.to_string());
            cervus_launcher::diagnostics::log_error(&message);
            let _ = rfd::MessageDialog::new()
                .set_title(cervus_launcher::ui::copy::FATAL_TITLE)
                .set_description(message)
                .set_level(rfd::MessageLevel::Error)
                .show();
            std::process::ExitCode::FAILURE
        }
    }
}
