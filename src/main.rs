use std::error::Error;
use std::path::PathBuf;
use std::{env, fs};

use eframe::egui;
use ehelper::app::App;
use ehelper::db;
use ehelper::projects::Store;

/// Matches the name of the `.desktop` file, so the desktop shows the right icon.
const APP_ID: &str = "ehelper";

fn main() -> Result<(), Box<dyn Error>> {
    let folder = data_folder()?;
    fs::create_dir_all(&folder)?;
    let database = folder.join("ehelper.db");
    let connection =
        db::open(&database).map_err(|e| format!("Can't open {}: {e}", database.display()))?;

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id(APP_ID)
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size([800.0, 500.0]),
        ..Default::default()
    };
    eframe::run_native(
        "ehelper",
        options,
        Box::new(|cc| Ok(Box::new(App::new(Store::new(connection), &cc.egui_ctx)?))),
    )?;
    Ok(())
}

/// `~/.local/share/ehelper`, unless `EHELPER_DATA_DIR` names another folder.
fn data_folder() -> Result<PathBuf, Box<dyn Error>> {
    if let Some(folder) = env::var_os("EHELPER_DATA_DIR") {
        return Ok(folder.into());
    }
    let dirs = directories::ProjectDirs::from("", "", APP_ID)
        .ok_or("Can't find your home folder to store data in")?;
    Ok(dirs.data_dir().to_owned())
}
