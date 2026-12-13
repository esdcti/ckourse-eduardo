use serde::Serialize;

use crate::portable::PortableState;
use crate::AppDataDir;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortableInfo {
    pub is_portable: bool,
    pub data_dir: String,
    pub custom_data_dir: Option<String>,
}

#[tauri::command]
pub fn get_portable_info(state: tauri::State<'_, PortableState>) -> PortableInfo {
    let custom = state.custom_data_dir.lock().ok().and_then(|g| g.clone());
    PortableInfo {
        is_portable: state.is_portable,
        data_dir: state.data_dir.to_string_lossy().to_string(),
        custom_data_dir: custom,
    }
}

#[tauri::command]
pub fn set_custom_data_dir(
    app_data: tauri::State<'_, AppDataDir>,
    portable_state: tauri::State<'_, PortableState>,
    path: String,
) -> Result<String, String> {
    // Don't allow changing if in portable mode
    if portable_state.is_portable {
        return Err("Não é possível alterar o local do banco em modo portátil".to_string());
    }

    crate::portable::save_custom_data_dir(&app_data.0, &path)?;

    // Update the state for the current session info
    if let Ok(mut guard) = portable_state.custom_data_dir.lock() {
        if path.is_empty() {
            *guard = None;
        } else {
            *guard = Some(path.clone());
        }
    }

    Ok("Reinicie o app para aplicar a mudança.".to_string())
}

#[tauri::command]
pub fn export_database(
    db_state: tauri::State<'_, crate::db::DbState>,
    destination: String,
) -> Result<String, String> {
    // Usa a API de backup do SQLite: inclui o que ainda está no arquivo -wal
    // (uma cópia direta do .db perdia o progresso mais recente).
    let conn = db_state.conn.lock().map_err(|e| e.to_string())?;
    conn.backup(
        rusqlite::DatabaseName::Main,
        &destination,
        None::<fn(rusqlite::backup::Progress)>,
    )
    .map_err(|e| format!("Erro ao exportar: {}", e))?;
    Ok(format!("Banco exportado para: {}", destination))
}

#[tauri::command]
pub fn import_database(
    portable_state: tauri::State<'_, PortableState>,
    db_state: tauri::State<'_, crate::db::DbState>,
    source: String,
) -> Result<String, String> {
    let source_path = std::path::Path::new(&source);
    if !source_path.exists() {
        return Err("Arquivo de origem não encontrado.".to_string());
    }

    let mut conn = db_state.conn.lock().map_err(|e| e.to_string())?;

    // Backup consistente do banco atual antes de substituir
    let backup_path = portable_state.data_dir.join("ckourse_backup.db");
    conn.backup(
        rusqlite::DatabaseName::Main,
        &backup_path,
        None::<fn(rusqlite::backup::Progress)>,
    )
    .map_err(|e| format!("Erro ao criar backup: {}", e))?;

    // Restaura pela conexão aberta (copiar o arquivo por cima de um banco em
    // modo WAL aberto podia corromper os dados ao reiniciar).
    conn.restore(
        rusqlite::DatabaseName::Main,
        source_path,
        None::<fn(rusqlite::backup::Progress)>,
    )
    .map_err(|e| format!("Erro ao importar: {}", e))?;

    Ok("Banco importado com sucesso. Reinicie o app.".to_string())
}
