mod commands;

use std::sync::Arc;

use review::app::{App, HostFactory};
use review::credentials::Credentials;
use review::host::gitlab::GitLab;
use review::secrets::KeychainStore;
use review::store::Store;
use tauri::Manager;

/// `call-trail-askpass` is built next to the app (`cargo build --workspace`).
fn askpass_helper() -> Option<std::path::PathBuf> {
    let name = if cfg!(windows) {
        "call-trail-askpass.exe"
    } else {
        "call-trail-askpass"
    };
    let p = std::env::current_exe().ok()?.parent()?.join(name);
    p.exists().then_some(p)
}

pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let store = Store::open(&dir.join("review.db"))?;
            let factory: HostFactory =
                Arc::new(|settings, token| Ok(Box::new(GitLab::new(&settings.server_url, token)?)));
            let state = App::new(
                dir,
                Credentials::system(Box::new(KeychainStore::new())),
                store,
                factory,
                askpass_helper(),
            );
            app.manage(Arc::new(state));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::save_settings,
            commands::open_mr,
            commands::recent,
            commands::list_comments,
            commands::set_reviewed,
            commands::add_line_comment,
            commands::set_general_comment,
            commands::edit_comment,
            commands::delete_comment,
            commands::submit,
            commands::read_file,
        ])
        .run(tauri::generate_context!())
        .expect("error while running call-trail");
}
