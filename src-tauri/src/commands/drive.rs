
use tokio::net::TcpListener;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tauri::Emitter;

use crate::db::{self, DbState};
use crate::parser::{ParsedCourse, ParsedSection, ParsedLesson, ParsedResource, ResourceType, Confidence};
const REDIRECT_URI: &str = "http://127.0.0.1:3456";

const DEFAULT_CLIENT_ID: &str = "873301581649-s748k7pv47orvlpl07djm5kiu8gjkqca.apps.googleusercontent.com";
const DEFAULT_CLIENT_SECRET: &str = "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";
#[derive(Serialize, Deserialize, Debug)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: u64,
    token_type: String,
}

#[tauri::command]
pub async fn get_google_drive_auth_url(state: tauri::State<'_, DbState>) -> Result<String, String> {
    let (client_id, _) = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let settings = db::get_all_settings(&conn).map_err(|e| e.to_string())?;
        
        let cid = settings.iter().find(|(k, _)| k == "gdrive_client_id").map(|(_, v)| v.clone()).filter(|v| !v.trim().is_empty()).unwrap_or_else(|| DEFAULT_CLIENT_ID.to_string());
        let sec = settings.iter().find(|(k, _)| k == "gdrive_client_secret").map(|(_, v)| v.clone()).filter(|v| !v.trim().is_empty()).unwrap_or_else(|| DEFAULT_CLIENT_SECRET.to_string());
        (cid, sec)
    };

    let auth_url = format!(
        "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=code&scope=https://www.googleapis.com/auth/drive.readonly%20https://www.googleapis.com/auth/drive.appdata&access_type=offline&prompt=consent",
        urlencoding::encode(&client_id),
        urlencoding::encode(REDIRECT_URI)
    );

    Ok(auth_url)
}

/// Geração da tentativa de login atual. Uma nova tentativa encerra a anterior
/// (que estaria segurando a porta 3456), evitando "Porta 3456 ocupada".
static OAUTH_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

const OAUTH_SUCCESS_HTML: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n<html><head><meta name='viewport' content='width=device-width,initial-scale=1'><style>body{font-family:sans-serif;display:flex;justify-content:center;align-items:center;height:100vh;margin:0;background:#09090b;color:#fafafa;text-align:center;}</style></head><body><div><h1 style='color:#3b82f6;'>✅ Autorização recebida!</h1><p>Volte ao Ckourse para concluir a conexão com o Google Drive.</p><p style='color:#71717a;'>Pode fechar esta janela.</p><script>setTimeout(()=>window.close(), 2000);</script></div></body></html>";

fn oauth_error_html(msg: &str) -> String {
    format!(
        "HTTP/1.1 400 Bad Request\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n<html><head><meta name='viewport' content='width=device-width,initial-scale=1'></head><body style='font-family:sans-serif;text-align:center;padding-top:30vh'><h1>Erro de Autenticação</h1><p>{}</p><p>Volte ao aplicativo e tente novamente.</p></body></html>",
        msg
    )
}

/// Extrai o valor de um parâmetro da query string da primeira linha HTTP.
fn query_param<'a>(request_line: &'a str, name: &str) -> Option<&'a str> {
    let path = request_line.split_whitespace().nth(1)?;
    let query = path.split_once('?')?.1;
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        if k == name { Some(v) } else { None }
    })
}

#[tauri::command]
pub async fn start_google_drive_oauth_server(
    state: tauri::State<'_, DbState>,
) -> Result<String, String> {
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    let (client_id, client_secret) = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let settings = db::get_all_settings(&conn).map_err(|e| e.to_string())?;
        
        let cid = settings.iter().find(|(k, _)| k == "gdrive_client_id").map(|(_, v)| v.clone()).filter(|v| !v.trim().is_empty()).unwrap_or_else(|| DEFAULT_CLIENT_ID.to_string());
        let sec = settings.iter().find(|(k, _)| k == "gdrive_client_secret").map(|(_, v)| v.clone()).filter(|v| !v.trim().is_empty()).unwrap_or_else(|| DEFAULT_CLIENT_SECRET.to_string());
        (cid, sec)
    };

    // Encerra uma tentativa anterior que ainda esteja aguardando
    let my_gen = OAUTH_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;

    // A tentativa anterior verifica a geração a cada 500ms: tenta o bind por até 3s
    let mut listener = None;
    let mut last_err = String::new();
    for _ in 0..12 {
        match TcpListener::bind("127.0.0.1:3456").await {
            Ok(l) => {
                listener = Some(l);
                break;
            }
            Err(e) => {
                last_err = e.to_string();
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }
    }
    let listener = listener
        .ok_or_else(|| format!("Porta 3456 ocupada. Tente novamente. {}", last_err))?;

    // Aceita várias conexões: navegadores (principalmente Chrome no Android) abrem
    // pré-conexões vazias e pedem /favicon.ico antes/depois do redirecionamento real.
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        if OAUTH_GENERATION.load(Ordering::SeqCst) != my_gen {
            return Err("Tentativa de login substituída por uma nova.".to_string());
        }
        if Instant::now() >= deadline {
            return Err("Tempo esgotado aguardando a autorização do Google.".to_string());
        }

        let accepted = tokio::time::timeout(Duration::from_millis(500), listener.accept()).await;
        let mut stream = match accepted {
            Ok(Ok((stream, _))) => stream,
            Ok(Err(_)) | Err(_) => continue, // erro no accept ou tick de verificação
        };

        let mut buffer = [0u8; 4096];
        let n = match tokio::time::timeout(Duration::from_secs(5), stream.read(&mut buffer)).await {
            Ok(Ok(n)) if n > 0 => n,
            _ => continue, // pré-conexão vazia
        };
        let request = String::from_utf8_lossy(&buffer[..n]).to_string();
        let line = request.lines().next().unwrap_or("").to_string();

        if !line.starts_with("GET /") {
            continue;
        }

        if let Some(err) = query_param(&line, "error") {
            let _ = stream.write_all(oauth_error_html("Acesso não autorizado.").as_bytes()).await;
            return Err(format!("Autorização negada pelo Google: {}", err));
        }

        let code = match query_param(&line, "code") {
            Some(c) if !c.is_empty() => urlencoding::decode(c).map(|c| c.into_owned()).unwrap_or_else(|_| c.to_string()),
            _ => {
                // favicon.ico ou outra requisição sem código: responde e continua aguardando
                let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                continue;
            }
        };

        // Responde ao navegador JÁ: no Android, neste momento o app está em segundo
        // plano (o navegador está na frente) e o sistema pode bloquear a rede do app
        // (economia de dados/bateria). A troca do código pelo token é feita abaixo
        // com novas tentativas, e conclui quando o usuário volta ao aplicativo.
        let _ = stream.write_all(OAUTH_SUCCESS_HTML.as_bytes()).await;
        let _ = stream.shutdown().await;
        drop(stream);

        let client = Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .unwrap_or_else(|_| Client::new());
        let params = [
            ("client_id", client_id.as_str()),
            ("client_secret", client_secret.as_str()),
            ("code", code.as_str()),
            ("grant_type", "authorization_code"),
            ("redirect_uri", REDIRECT_URI),
        ];

        // O código de autorização vale ~10 min; tenta por até 3 min
        let exchange_deadline = Instant::now() + Duration::from_secs(180);
        let mut attempt: u32 = 0;
        let res = loop {
            attempt += 1;
            match client.post("https://oauth2.googleapis.com/token").form(&params).send().await {
                Ok(r) => break r,
                Err(e) => {
                    crate::debug_log::log(format!("[oauth] tentativa {} de obter token falhou: {}", attempt, e));
                    if Instant::now() >= exchange_deadline {
                        return Err(format!("Erro de rede ao obter token: {}", e));
                    }
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
            }
        };

        if res.status().is_success() {
            let token_res: TokenResponse = res.json().await.map_err(|e| e.to_string())?;

            {
                let conn = state.conn.lock().map_err(|e| e.to_string())?;
                db::set_setting(&conn, "gdrive_access_token", &token_res.access_token).map_err(|e| e.to_string())?;
                if let Some(refresh) = token_res.refresh_token {
                    db::set_setting(&conn, "gdrive_refresh_token", &refresh).map_err(|e| e.to_string())?;
                }
            }

            return Ok("Autenticado com sucesso".to_string());
        } else {
            let err_text = res.text().await.unwrap_or_default();
            crate::debug_log::log(format!("[oauth] Google recusou o código: {}", err_text));
            return Err(format!("Erro da API do Google: {}", err_text));
        }
    }
}

#[derive(Serialize, Deserialize, Debug)]
struct DriveFile {
    id: String,
    name: String,
    #[serde(rename = "mimeType")]
    mime_type: String,
    size: Option<String>,
    #[serde(rename = "thumbnailLink")]
    thumbnail_link: Option<String>,
}

#[derive(Serialize, Deserialize, Debug)]
struct DriveListResponse {
    files: Vec<DriveFile>,
}

#[derive(Deserialize, Debug)]
struct DriveFileName {
    name: String,
}

pub(crate) async fn get_valid_token(state: &tauri::State<'_, DbState>) -> Result<String, String> {
    let access_token = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let settings = db::get_all_settings(&conn).map_err(|e| e.to_string())?;
        settings.into_iter().find(|(k, _)| k == "gdrive_access_token").map(|(_, v)| v)
    };
    access_token.ok_or("Conta não conectada. Conecte o Google Drive nas configurações.".to_string())
}

pub(crate) async fn force_refresh_token(state: &tauri::State<'_, DbState>) -> Result<String, String> {
    let (refresh_token, client_id, client_secret) = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let settings = db::get_all_settings(&conn).map_err(|e| e.to_string())?;
        
        let rt = settings.iter().find(|(k, _)| k == "gdrive_refresh_token").map(|(_, v)| v.clone()).ok_or("Refresh token ausente")?;
        let cid = settings.iter().find(|(k, _)| k == "gdrive_client_id").map(|(_, v)| v.clone()).filter(|v| !v.trim().is_empty()).unwrap_or_else(|| DEFAULT_CLIENT_ID.to_string());
        let sec = settings.iter().find(|(k, _)| k == "gdrive_client_secret").map(|(_, v)| v.clone()).filter(|v| !v.trim().is_empty()).unwrap_or_else(|| DEFAULT_CLIENT_SECRET.to_string());
        
        (rt, cid, sec)
    };

    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(4))
        .build()
        .map_err(|e| format!("Falha ao criar HTTP client: {}", e))?;
    let params = [
        ("client_id", client_id.as_str()),
        ("client_secret", client_secret.as_str()),
        ("refresh_token", refresh_token.as_str()),
        ("grant_type", "refresh_token"),
    ];

    let res = client.post("https://oauth2.googleapis.com/token")
        .form(&params)
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if res.status().is_success() {
        let token_res: TokenResponse = res.json().await.map_err(|e| e.to_string())?;
        let new_token = token_res.access_token;
        
        {
            let conn = state.conn.lock().map_err(|e| e.to_string())?;
            db::set_setting(&conn, "gdrive_access_token", &new_token).map_err(|e| e.to_string())?;
        }
        
        Ok(new_token)
    } else {
        Err("Falha ao renovar token. Por favor, reconecte sua conta do Google Drive nas configurações.".to_string())
    }
}

async fn fetch_folder(token: &str, folder_id: &str) -> Result<Vec<DriveFile>, String> {
    let client = Client::new();
    let url = format!(
        "https://www.googleapis.com/drive/v3/files?q='{}'+in+parents+and+trashed=false&fields=files(id,name,mimeType,size,thumbnailLink)&pageSize=1000&orderBy=name",
        folder_id
    );
    let res = client.get(&url)
        .header("Authorization", format!("Bearer {}", token))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    
    if res.status().is_success() {
        let list: DriveListResponse = res.json().await.map_err(|e| e.to_string())?;
        Ok(list.files)
    } else if res.status() == 401 {
        Err("401".to_string())
    } else {
        let err = res.text().await.unwrap_or_default();
        Err(format!("Drive API Error: {}", err))
    }
}

async fn fetch_folder_with_retry(state: &tauri::State<'_, DbState>, folder_id: &str) -> Result<Vec<DriveFile>, String> {
    let mut token = get_valid_token(state).await?;
    match fetch_folder(&token, folder_id).await {
        Ok(files) => Ok(files),
        Err(e) if e == "401" => {
            token = force_refresh_token(state).await?;
            fetch_folder(&token, folder_id).await.map_err(|e| if e == "401" { "Sessão expirada. Reconecte.".to_string() } else { e })
        },
        Err(e) => Err(e)
    }
}

async fn get_folder_name(state: &tauri::State<'_, DbState>, folder_id: &str) -> Result<String, String> {
    let mut token = get_valid_token(state).await?;
    
    let client = Client::new();
    let url = format!("https://www.googleapis.com/drive/v3/files/{}?fields=name", folder_id);
    
    let mut res = client.get(&url)
        .header("Authorization", format!("Bearer {}", token))
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if res.status() == 401 {
        token = force_refresh_token(state).await?;
        res = client.get(&url)
            .header("Authorization", format!("Bearer {}", token))
            .send()
            .await
            .map_err(|e| e.to_string())?;
    }

    if res.status().is_success() {
        let file: DriveFileName = res.json().await.map_err(|e| e.to_string())?;
        Ok(file.name)
    } else {
        Err("Não foi possível acessar a pasta base. Verifique se o link está correto.".to_string())
    }
}

fn extract_folder_id(url: &str) -> Option<String> {
    if let Some(idx) = url.find("/folders/") {
        let start = idx + 9;
        let end = url[start..].find('?').map(|i| start + i).unwrap_or(url.len());
        Some(url[start..end].to_string())
    } else {
        None
    }
}

fn is_video(mime: &str, name: &str) -> bool {
    mime.starts_with("video/") || name.ends_with(".mp4") || name.ends_with(".mkv") || name.ends_with(".webm") || name.ends_with(".avi") || name.ends_with(".ts")
}

#[tauri::command]
pub async fn scan_google_drive(
    folder_url: String,
    state: tauri::State<'_, DbState>,
) -> Result<ParsedCourse, String> {
    let folder_id = extract_folder_id(&folder_url).ok_or("URL do Google Drive inválida. Deve conter /folders/ID")?;
    
    let course_title = get_folder_name(&state, &folder_id).await?;
    let root_files = fetch_folder_with_retry(&state, &folder_id).await?;
    
    let mut sections = Vec::new();
    let mut course_resources = Vec::new();
    let mut total_video_count = 0;
    
    let mut root_lessons = Vec::new();
    let mut order_counter = 1;
    let mut subfolders = Vec::new();
    let mut course_thumbnail: Option<String> = None;

    for file in root_files {
        if file.mime_type == "application/vnd.google-apps.folder" {
            subfolders.push(file);
        } else if is_video(&file.mime_type, &file.name) {
            if course_thumbnail.is_none() && file.thumbnail_link.is_some() {
                course_thumbnail = file.thumbnail_link.clone();
            }
            root_lessons.push(ParsedLesson {
                title: file.name.replace(".mp4", "").replace(".mkv", ""),
                order: order_counter,
                video_path: format!("gdrive://{}", file.id),
                duration_secs: 0,
                subtitles: vec![],
                resources: vec![],
            });
            order_counter += 1;
            total_video_count += 1;
        } else {
            course_resources.push(ParsedResource {
                title: file.name.clone(),
                path: format!("gdrive://{}", file.id),
                resource_type: ResourceType::Document,
            });
        }
    }

    if !root_lessons.is_empty() {
        sections.push(ParsedSection {
            title: "Módulo Principal".to_string(),
            order: 1,
            lessons: root_lessons,
        });
    }

    let mut section_order = if sections.is_empty() { 1 } else { 2 };

    for folder in subfolders {
        let items = fetch_folder_with_retry(&state, &folder.id).await?;
        let mut lessons = Vec::new();
        let mut lesson_order = 1;
        
        for item in items {
            if is_video(&item.mime_type, &item.name) {
                if course_thumbnail.is_none() && item.thumbnail_link.is_some() {
                    course_thumbnail = item.thumbnail_link.clone();
                }
                lessons.push(ParsedLesson {
                    title: item.name.replace(".mp4", "").replace(".mkv", ""),
                    order: lesson_order,
                    video_path: format!("gdrive://{}", item.id),
                    duration_secs: 0,
                    subtitles: vec![],
                    resources: vec![],
                });
                lesson_order += 1;
                total_video_count += 1;
            }
        }
        
        if !lessons.is_empty() {
            sections.push(ParsedSection {
                title: folder.name,
                order: section_order,
                lessons,
            });
            section_order += 1;
        }
    }

    if sections.is_empty() {
        return Err("Nenhum vídeo encontrado nesta pasta ou subpastas.".to_string());
    }

    Ok(ParsedCourse {
        title: course_title,
        description: None,
        thumbnail_path: course_thumbnail,
        sections,
        resources: course_resources,
        confidence: Confidence::High,
        confidence_reasons: vec!["Google Drive parsing".to_string()],
        total_video_count,
        folder_path: folder_url,
    })
}

#[derive(Deserialize)]
struct AppDataFile {
    id: String,
    #[serde(rename = "modifiedTime")]
    modified_time: Option<String>,
}

#[derive(Deserialize)]
struct AppDataList {
    files: Vec<AppDataFile>,
}

#[derive(Serialize)]
pub struct SyncStatus {
    pub needs_sync: bool,
    pub drive_modified_time: Option<String>,
}

#[tauri::command]
pub async fn check_drive_sync_status(
    state: tauri::State<'_, DbState>,
) -> Result<SyncStatus, String> {
    let mut token = get_valid_token(&state).await?;
    let client = Client::new();

    let search_url = "https://www.googleapis.com/drive/v3/files?spaces=appDataFolder&q=name='ckourse.db'&fields=files(id,modifiedTime)";
    let mut search_res = client.get(search_url)
        .header("Authorization", format!("Bearer {}", token))
        .send().await.map_err(|e| e.to_string())?;

    if search_res.status() == 401 {
        token = force_refresh_token(&state).await?;
        search_res = client.get(search_url)
            .header("Authorization", format!("Bearer {}", token))
            .send().await.map_err(|e| e.to_string())?;
    }

    if !search_res.status().is_success() {
        return Err(format!("Erro ao buscar status: {}", search_res.text().await.unwrap_or_default()));
    }
    
    let search_data: AppDataList = search_res.json().await.map_err(|e| e.to_string())?;
    let drive_file = search_data.files.first();
    
    let drive_modified_time = drive_file.and_then(|f| f.modified_time.clone());

    let local_last_sync = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let settings = db::get_all_settings(&conn).unwrap_or_default();
        settings.into_iter().find(|(k, _)| k == "gdrive_last_sync_time").map(|(_, v)| v)
    };

    let needs_sync = match (&drive_modified_time, &local_last_sync) {
        (Some(drive_time), Some(local_time)) => drive_time != local_time,
        (Some(_), None) => true, // cloud has data, we never synced
        (None, _) => false, // cloud has no data
    };

    Ok(SyncStatus {
        needs_sync,
        drive_modified_time,
    })
}

/// Serializa backup/restore: o sincronismo da inicialização, o debounce do
/// frontend, o flush ao fechar e os botões manuais nunca rodam ao mesmo tempo.
fn sync_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

/// Gera uma cópia consistente e autocontida do banco com `VACUUM INTO`.
/// Ler o .db direto do disco (mesmo após checkpoint) pode pegar o arquivo no
/// meio de uma escrita/auto-checkpoint e subir um banco corrompido.
fn snapshot_database(state: &tauri::State<'_, DbState>, dest: &std::path::Path) -> Result<(), String> {
    remove_sqlite_files(dest);
    let dest_str = dest.to_str().ok_or("Caminho inválido para o snapshot do banco")?;
    {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("VACUUM INTO ?1", rusqlite::params![dest_str])
            .map_err(|e| format!("Erro ao gerar snapshot do banco: {}", e))?;
    }
    // Garante que o arquivo não dependa de um -wal separado.
    let snap = rusqlite::Connection::open(dest).map_err(|e| format!("Erro ao abrir snapshot: {}", e))?;
    snap.execute_batch("PRAGMA journal_mode = DELETE;")
        .map_err(|e| format!("Erro ao preparar snapshot: {}", e))?;
    Ok(())
}

fn remove_sqlite_files(path: &std::path::Path) {
    let _ = std::fs::remove_file(path);
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut p = path.as_os_str().to_owned();
        p.push(suffix);
        let _ = std::fs::remove_file(std::path::PathBuf::from(p));
    }
}

/// Confere a integridade do banco baixado antes de anexar/mesclar.
fn validate_downloaded_db(path: &std::path::Path) -> Result<(), String> {
    let c = rusqlite::Connection::open(path).map_err(|e| format!("Banco da nuvem ilegível: {}", e))?;
    let check: String = c
        .query_row("PRAGMA quick_check", [], |r| r.get(0))
        .map_err(|e| format!("Banco da nuvem ilegível: {}", e))?;
    if check != "ok" {
        return Err(format!("Banco da nuvem corrompido ({}). Merge cancelado.", check));
    }
    Ok(())
}

#[tauri::command]
pub async fn backup_database_to_drive(
    portable_state: tauri::State<'_, crate::portable::PortableState>,
    state: tauri::State<'_, DbState>,
) -> Result<String, String> {
    let _sync_guard = sync_lock().lock().await;
    let mut token = get_valid_token(&state).await?;
    let client = Client::new();

    // Snapshot consistente do banco local (VACUUM INTO)
    let snapshot_path = portable_state.data_dir.join("ckourse_upload.db");
    snapshot_database(&state, &snapshot_path)?;
    let file_bytes = tokio::fs::read(&snapshot_path).await;
    remove_sqlite_files(&snapshot_path);
    let file_bytes = file_bytes.map_err(|e| format!("Erro ao ler snapshot do banco: {}", e))?;

    let search_url = "https://www.googleapis.com/drive/v3/files?spaces=appDataFolder&q=name='ckourse.db'";
    let mut search_res = client.get(search_url)
        .header("Authorization", format!("Bearer {}", token))
        .send().await.map_err(|e| e.to_string())?;

    if search_res.status() == 401 {
        token = force_refresh_token(&state).await?;
        search_res = client.get(search_url)
            .header("Authorization", format!("Bearer {}", token))
            .send().await.map_err(|e| e.to_string())?;
    }

    if !search_res.status().is_success() {
        return Err(format!("Erro ao buscar backup: {}", search_res.text().await.unwrap_or_default()));
    }
    
    let search_data: AppDataList = search_res.json().await.map_err(|e| e.to_string())?;
    let existing_file_id = search_data.files.first().map(|f| f.id.clone());

    if let Some(file_id) = existing_file_id {
        let upload_url = format!("https://www.googleapis.com/upload/drive/v3/files/{}?uploadType=media", file_id);
        let res = client.patch(&upload_url)
            .header("Authorization", format!("Bearer {}", token))
            .header("Content-Type", "application/octet-stream")
            .body(file_bytes)
            .send().await.map_err(|e| e.to_string())?;
        
        if res.status().is_success() {
            Ok("Backup atualizado com sucesso!".to_string())
        } else {
            Err(format!("Erro ao atualizar backup: {}", res.text().await.unwrap_or_default()))
        }
    } else {
        let metadata_url = "https://www.googleapis.com/drive/v3/files";
        let metadata_res = client.post(metadata_url)
            .header("Authorization", format!("Bearer {}", token))
            .json(&serde_json::json!({
                "name": "ckourse.db",
                "parents": ["appDataFolder"]
            }))
            .send().await.map_err(|e| e.to_string())?;

        if !metadata_res.status().is_success() {
            return Err(format!("Erro ao criar metadados do backup: {}", metadata_res.text().await.unwrap_or_default()));
        }

        let metadata_data: AppDataFile = metadata_res.json().await.map_err(|e| e.to_string())?;
        
        let upload_url = format!("https://www.googleapis.com/upload/drive/v3/files/{}?uploadType=media", metadata_data.id);
        let res = client.patch(&upload_url)
            .header("Authorization", format!("Bearer {}", token))
            .header("Content-Type", "application/octet-stream")
            .body(file_bytes)
            .send().await.map_err(|e| e.to_string())?;
        
        if res.status().is_success() {
            // Update local last_sync_time if we get the modifiedTime, but patch doesn't return it easily unless fields are requested.
            // We can just rely on the next startup check.
            Ok("Backup criado com sucesso!".to_string())
        } else {
            Err(format!("Erro ao fazer upload do backup: {}", res.text().await.unwrap_or_default()))
        }
    }
}

#[tauri::command]
pub async fn restore_database_from_drive(
    portable_state: tauri::State<'_, crate::portable::PortableState>,
    state: tauri::State<'_, DbState>,
) -> Result<String, String> {
    let _sync_guard = sync_lock().lock().await;
    let mut token = get_valid_token(&state).await?;
    let client = Client::new();

    let search_url = "https://www.googleapis.com/drive/v3/files?spaces=appDataFolder&q=name='ckourse.db'";
    let mut search_res = client.get(search_url)
        .header("Authorization", format!("Bearer {}", token))
        .send().await.map_err(|e| e.to_string())?;

    if search_res.status() == 401 {
        token = force_refresh_token(&state).await?;
        search_res = client.get(search_url)
            .header("Authorization", format!("Bearer {}", token))
            .send().await.map_err(|e| e.to_string())?;
    }

    if !search_res.status().is_success() {
        return Err(format!("Erro ao buscar backup: {}", search_res.text().await.unwrap_or_default()));
    }
    
    let search_data: AppDataList = search_res.json().await.map_err(|e| e.to_string())?;
    let existing_file_id = match search_data.files.first() {
        Some(f) => f.id.clone(),
        None => return Err("Nenhum backup encontrado na nuvem.".to_string()),
    };

    let download_url = format!("https://www.googleapis.com/drive/v3/files/{}?alt=media", existing_file_id);
    let mut download_res = client.get(&download_url)
        .header("Authorization", format!("Bearer {}", token))
        .send().await.map_err(|e| e.to_string())?;

    if download_res.status() == 401 {
        token = force_refresh_token(&state).await?;
        download_res = client.get(&download_url)
            .header("Authorization", format!("Bearer {}", token))
            .send().await.map_err(|e| e.to_string())?;
    }

    if !download_res.status().is_success() {
        return Err(format!("Erro ao fazer download do backup: {}", download_res.text().await.unwrap_or_default()));
    }

    let bytes = download_res.bytes().await.map_err(|e| e.to_string())?;

    if bytes.is_empty() {
        return Err("Backup da nuvem está vazio.".to_string());
    }

    // SAFETY BACKUP: snapshot consistente do banco atual antes de mesclar
    let safety_backup_path = portable_state.data_dir.join("ckourse_safety_backup.db");
    if let Err(e) = snapshot_database(&state, &safety_backup_path) {
        crate::debug_log::log(format!("[sync] falha no backup de segurança: {}", e));
    }

    let temp_db_path = portable_state.data_dir.join("ckourse_restored.db");
    remove_sqlite_files(&temp_db_path);
    std::fs::write(&temp_db_path, bytes).map_err(|e| format!("Erro ao salvar banco baixado: {}", e))?;

    // Valida a integridade antes de anexar
    if let Err(e) = validate_downloaded_db(&temp_db_path) {
        remove_sqlite_files(&temp_db_path);
        return Err(e);
    }

    {
        let _conn = state.conn.lock().map_err(|e| e.to_string())?;
        
        // Detach if previously left attached due to an error
        let _ = _conn.execute_batch("DETACH DATABASE remote;");

        // Ensure the downloaded database is intact and attach it
        _conn.execute("ATTACH DATABASE ?1 AS remote", rusqlite::params![temp_db_path.to_str().unwrap()])
            .map_err(|e| format!("Erro ao anexar banco remoto: {}", e))?;

        // SMART MERGE LOGIC (tudo em uma transação: ou mescla tudo, ou nada)
        let merge_result = run_smart_merge(&_conn);

        if let Err(e) = merge_result {
            let _ = _conn.execute_batch("ROLLBACK;");
            let _ = _conn.execute_batch("DETACH DATABASE remote;");
            let _ = std::fs::remove_file(&temp_db_path);
            return Err(e);
        }

        // Finally, detach the remote database
        let _ = _conn.execute_batch("DETACH DATABASE remote;");
    }

    let _ = std::fs::remove_file(temp_db_path);

    Ok("Backup restaurado com sucesso! Atualize o app para ver os dados.".to_string())
}

/// Mescla o banco remoto (anexado como `remote`) no banco local.
/// Executa em uma única transação; em caso de erro quem chama faz ROLLBACK.
fn run_smart_merge(conn: &rusqlite::Connection) -> Result<(), String> {
    let remote_has_table = |name: &str| -> bool {
        conn.query_row(
            "SELECT COUNT(*) > 0 FROM remote.sqlite_master WHERE type = 'table' AND name = ?1",
            rusqlite::params![name],
            |row| row.get(0),
        )
        .unwrap_or(false)
    };
    let remote_has_column = |table: &str, column: &str| -> bool {
        conn.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info(?1, 'remote') WHERE name = ?2",
            rusqlite::params![table, column],
            |row| row.get(0),
        )
        .unwrap_or(false)
    };

    // Banco remoto precisa ter ao menos as tabelas principais
    for t in ["courses", "sections", "lessons"] {
        if !remote_has_table(t) {
            return Err(format!("Backup remoto inválido: tabela '{}' ausente", t));
        }
    }

    conn.execute_batch("BEGIN IMMEDIATE;")
        .map_err(|e| format!("Erro ao iniciar transação de merge: {}", e))?;

    // 1. Courses: atualiza metadados se o remoto for mais novo.
    //    NÃO copia folder_path/thumbnail_path: são caminhos específicos de cada
    //    dispositivo (D:\... no Windows x /storage/... no Android).
    conn.execute_batch("
        UPDATE courses AS local_c SET
            title = remote_c.title,
            author = remote_c.author,
            accent_color = remote_c.accent_color,
            category = remote_c.category,
            description = remote_c.description,
            last_watched = remote_c.last_watched,
            updated_at = remote_c.updated_at
        FROM remote.courses AS remote_c
        WHERE local_c.id = remote_c.id AND remote_c.updated_at > local_c.updated_at;
    ").map_err(|e| format!("Erro ao mesclar courses: {}", e))?;

    // 2. Insert Missing Courses
    conn.execute_batch("
        INSERT OR IGNORE INTO courses (id, title, author, accent_color, category, description, thumbnail_path, folder_path, last_watched, created_at, updated_at)
        SELECT id, title, author, accent_color, category, description, thumbnail_path, folder_path, last_watched, created_at, updated_at
        FROM remote.courses;
    ").map_err(|e| format!("Erro ao inserir novos courses: {}", e))?;

    // 3. Merge Sections (Insert Missing)
    conn.execute_batch("
        INSERT OR IGNORE INTO sections (id, course_id, title, sort_order)
        SELECT id, course_id, title, sort_order FROM remote.sections;
    ").map_err(|e| format!("Erro ao inserir novas sections: {}", e))?;

    // 4. Lessons: progresso do remoto vence se for mais novo.
    //    Exige o mesmo título para não aplicar progresso em uma aula diferente
    //    caso os IDs tenham colidido (cursos importados separadamente).
    let has_updated_at = remote_has_column("lessons", "updated_at");

    if has_updated_at {
        conn.execute_batch("
            UPDATE lessons AS local_l SET
                completed = remote_l.completed,
                is_last_watched = remote_l.is_last_watched,
                duration = CASE WHEN remote_l.duration > 0 THEN remote_l.duration ELSE local_l.duration END,
                last_position = remote_l.last_position,
                updated_at = remote_l.updated_at
            FROM remote.lessons AS remote_l
            WHERE local_l.id = remote_l.id
              AND local_l.title = remote_l.title
              AND remote_l.updated_at > local_l.updated_at;
        ").map_err(|e| format!("Erro ao mesclar lessons: {}", e))?;
    }

    // 5. Insert Missing Lessons
    if has_updated_at {
        conn.execute_batch("
            INSERT OR IGNORE INTO lessons (id, section_id, title, video_path, sort_order, completed, is_last_watched, duration, last_position, updated_at)
            SELECT id, section_id, title, video_path, sort_order, completed, is_last_watched, duration, last_position, updated_at
            FROM remote.lessons;
        ").map_err(|e| format!("Erro ao inserir novas lessons (com updated_at): {}", e))?;
    } else {
        conn.execute_batch("
            INSERT OR IGNORE INTO lessons (id, section_id, title, video_path, sort_order, completed, is_last_watched, duration, last_position)
            SELECT id, section_id, title, video_path, sort_order, completed, is_last_watched, duration, last_position
            FROM remote.lessons;
        ").map_err(|e| format!("Erro ao inserir novas lessons (sem updated_at): {}", e))?;
    }

    // Normaliza "última aula assistida": no máximo uma por curso (a mais recente).
    conn.execute_batch("
        UPDATE lessons SET is_last_watched = 0
        WHERE is_last_watched = 1 AND EXISTS (
            SELECT 1 FROM lessons AS other
            JOIN sections AS s_other ON s_other.id = other.section_id
            JOIN sections AS s_this ON s_this.id = lessons.section_id
            WHERE other.is_last_watched = 1
              AND other.id != lessons.id
              AND s_other.course_id = s_this.course_id
              AND (other.updated_at > lessons.updated_at
                   OR (other.updated_at = lessons.updated_at AND other.id > lessons.id))
        );
    ").map_err(|e| format!("Erro ao normalizar última aula assistida: {}", e))?;

    if remote_has_table("notes") {
        // 6. Notes: atualiza conteúdo somente se for de fato a mesma anotação
        //    (mesmo curso, aula e data de criação), evitando sobrescrever uma
        //    anotação diferente que recebeu o mesmo ID em outro dispositivo.
        conn.execute_batch("
            UPDATE notes AS local_n SET
                content = remote_n.content,
                updated_at = remote_n.updated_at
            FROM remote.notes AS remote_n
            WHERE local_n.id = remote_n.id
              AND local_n.course_id = remote_n.course_id
              AND local_n.lesson_id = remote_n.lesson_id
              AND local_n.created_at = remote_n.created_at
              AND remote_n.updated_at > local_n.updated_at;
        ").map_err(|e| format!("Erro ao mesclar notes: {}", e))?;

        // 7a. Notas remotas cujo ID está livre localmente: insere mantendo o ID.
        conn.execute_batch("
            INSERT INTO notes (id, course_id, lesson_id, lesson_title, content, created_at, updated_at)
            SELECT r.id, r.course_id, r.lesson_id, r.lesson_title, r.content, r.created_at, r.updated_at
            FROM remote.notes AS r
            WHERE NOT EXISTS (SELECT 1 FROM notes AS l WHERE l.id = r.id)
              AND r.course_id IN (SELECT id FROM courses)
              AND NOT EXISTS (
                  SELECT 1 FROM notes AS l
                  WHERE l.course_id = r.course_id AND l.lesson_id = r.lesson_id
                    AND l.created_at = r.created_at
              );
        ").map_err(|e| format!("Erro ao inserir novas notes: {}", e))?;

        // 7b. Colisão de ID (nota diferente criada offline em cada dispositivo):
        //     insere a remota com um novo ID em vez de descartá-la.
        conn.execute_batch("
            INSERT INTO notes (course_id, lesson_id, lesson_title, content, created_at, updated_at)
            SELECT r.course_id, r.lesson_id, r.lesson_title, r.content, r.created_at, r.updated_at
            FROM remote.notes AS r
            WHERE r.course_id IN (SELECT id FROM courses)
              AND NOT EXISTS (
                  SELECT 1 FROM notes AS l
                  WHERE l.course_id = r.course_id AND l.lesson_id = r.lesson_id
                    AND l.created_at = r.created_at
              );
        ").map_err(|e| format!("Erro ao inserir notes com conflito de ID: {}", e))?;
    }

    // 8. Additive Sync (cada tabela só se existir no backup remoto)
    if remote_has_table("bookmarks") {
        conn.execute_batch("
            INSERT OR IGNORE INTO bookmarks (course_id, created_at)
            SELECT course_id, created_at FROM remote.bookmarks
            WHERE course_id IN (SELECT id FROM courses);
        ").map_err(|e| format!("Erro ao mesclar bookmarks: {}", e))?;
    }
    if remote_has_table("favorites") {
        conn.execute_batch("
            INSERT OR IGNORE INTO favorites (lesson_id, created_at)
            SELECT lesson_id, created_at FROM remote.favorites
            WHERE lesson_id IN (SELECT id FROM lessons);
        ").map_err(|e| format!("Erro ao mesclar favorites: {}", e))?;
    }
    if remote_has_table("activity_log") {
        conn.execute_batch("
            INSERT OR IGNORE INTO activity_log (date) SELECT date FROM remote.activity_log;
        ").map_err(|e| format!("Erro ao mesclar activity_log: {}", e))?;
    }
    if remote_has_table("subtitles") {
        conn.execute_batch("
            INSERT OR IGNORE INTO subtitles (id, lesson_id, path, language, is_positional_match)
            SELECT id, lesson_id, path, language, is_positional_match FROM remote.subtitles;
        ").map_err(|e| format!("Erro ao mesclar subtitles: {}", e))?;
    }
    if remote_has_table("resources") {
        conn.execute_batch("
            INSERT OR IGNORE INTO resources (id, course_id, lesson_id, title, path, resource_type)
            SELECT id, course_id, lesson_id, title, path, resource_type FROM remote.resources;
        ").map_err(|e| format!("Erro ao mesclar resources: {}", e))?;
    }
    if remote_has_table("course_tags") {
        conn.execute_batch("
            INSERT OR IGNORE INTO course_tags (id, course_id, tag)
            SELECT id, course_id, tag FROM remote.course_tags;
        ").map_err(|e| format!("Erro ao mesclar course_tags: {}", e))?;
    }
    if remote_has_table("custom_categories") {
        conn.execute_batch("
            INSERT OR IGNORE INTO custom_categories (name) SELECT name FROM remote.custom_categories;
        ").map_err(|e| format!("Erro ao mesclar custom_categories: {}", e))?;
    }

    conn.execute_batch("COMMIT;")
        .map_err(|e| format!("Erro ao confirmar merge: {}", e))?;

    Ok(())
}

/// Returns the runtime platform so the frontend can adapt behavior
/// (e.g. cache-then-play for cloud videos on Android).
#[tauri::command]
pub fn get_runtime_platform() -> String {
    #[cfg(target_os = "android")]
    {
        "android".to_string()
    }
    #[cfg(target_os = "ios")]
    {
        "ios".to_string()
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        "desktop".to_string()
    }
}

/// Downloads a Google Drive video to a local cache file and returns its path.
///
/// On Android the WebView cannot reliably stream a progressive MP4 (moov atom
/// at the end of the file) over the `gdrive://` proxy: every seek costs a
/// network round-trip and the player loops on the metadata read until it fails
/// with MEDIA_ERR_SRC_NOT_SUPPORTED. Downloading the file once and serving it
/// from the local `stream://` protocol makes range reads instant and reliable.
///
/// The download runs inside a Tauri command (not the WebView request handler),
/// so it is not subject to wry's ~10s response timeout. Data is written to disk
/// in chunks to keep memory usage bounded.
#[tauri::command]
pub async fn cache_drive_video(
    app: tauri::AppHandle,
    state: tauri::State<'_, DbState>,
    file_id: String,
) -> Result<String, String> {
    use tauri::Manager;
    use tokio::io::AsyncWriteExt;

    // Google Drive file ids are limited to url-safe characters. Validate to
    // avoid any path traversal via the file name.
    if file_id.is_empty()
        || !file_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("ID de arquivo inválido".to_string());
    }

    let cache_dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("video-cache");
    std::fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;

    let final_path = cache_dir.join(format!("{}.mp4", file_id));

    // Cache hit: a fully downloaded file already exists.
    if let Ok(meta) = std::fs::metadata(&final_path) {
        if meta.len() > 0 {
            // Idempotent: fixes files cached before faststart existed; a no-op
            // for already-faststart files (just a quick header scan).
            faststart_in_place(&final_path);
            return Ok(final_path.to_string_lossy().to_string());
        }
    }

    let tmp_path = cache_dir.join(format!("{}.part", file_id));

    let mut token = get_valid_token(&state).await?;
    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())?;
    let url = format!(
        "https://www.googleapis.com/drive/v3/files/{}?alt=media&acknowledgeAbuse=true",
        file_id
    );

    const CHUNK: u64 = 8 * 1024 * 1024; // 8 MB per request keeps memory bounded
    let mut file = tokio::fs::File::create(&tmp_path)
        .await
        .map_err(|e| e.to_string())?;
    let mut offset: u64 = 0;
    let mut total: Option<u64> = None;
    let mut refreshed = false;
    let mut attempts: u32 = 0;
    const MAX_ATTEMPTS: u32 = 4;
    
    // Announce start
    let _ = app.emit("video-download-progress", 0.0);

    loop {
        let range = format!("bytes={}-{}", offset, offset + CHUNK - 1);
        let bearer = format!("Bearer {}", token.trim());

        // Send the request; retry transient network failures for this chunk.
        let resp = match client
            .get(&url)
            .header(reqwest::header::AUTHORIZATION, bearer)
            .header(reqwest::header::RANGE, range)
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                attempts += 1;
                if attempts >= MAX_ATTEMPTS {
                    let _ = tokio::fs::remove_file(&tmp_path).await;
                    return Err(format!("Falha de rede ao baixar vídeo: {}", e));
                }
                tokio::time::sleep(std::time::Duration::from_millis(500 * attempts as u64)).await;
                continue; // retry same offset (nothing was written)
            }
        };

        if resp.status() == reqwest::StatusCode::UNAUTHORIZED && !refreshed {
            refreshed = true;
            token = force_refresh_token(&state).await?;
            continue;
        }

        if !resp.status().is_success() {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return Err(format!(
                "Falha ao baixar vídeo (HTTP {})",
                resp.status().as_u16()
            ));
        }

        let has_content_range = resp.headers().contains_key(reqwest::header::CONTENT_RANGE);
        let chunk_total = resp
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.rsplit('/').next())
            .and_then(|s| s.trim().parse::<u64>().ok());

        // Read the body; retry transient read failures ("error decoding
        // response body" = connection dropped/stalled mid-download).
        let bytes = match resp.bytes().await {
            Ok(b) => b,
            Err(e) => {
                attempts += 1;
                if attempts >= MAX_ATTEMPTS {
                    let _ = tokio::fs::remove_file(&tmp_path).await;
                    return Err(format!("Falha ao baixar o vídeo (corpo): {}", e));
                }
                tokio::time::sleep(std::time::Duration::from_millis(500 * attempts as u64)).await;
                continue; // retry same offset (nothing was written)
            }
        };

        // Chunk succeeded: reset the retry counter.
        attempts = 0;
        if total.is_none() {
            total = chunk_total;
        }

        let n = bytes.len() as u64;
        if n > 0 {
            file.write_all(&bytes).await.map_err(|e| e.to_string())?;
            offset += n;
            
            if let Some(t) = total {
                let progress = (offset as f64 / t as f64).clamp(0.0, 1.0);
                let _ = app.emit("video-download-progress", progress);
            }
        }

        // Stop conditions.
        if !has_content_range {
            break; // server returned the whole file in one response
        }
        if let Some(t) = total {
            if offset >= t {
                break;
            }
        }
        if n == 0 || n < CHUNK {
            break; // reached EOF
        }
    }

    file.flush().await.map_err(|e| e.to_string())?;
    drop(file);

    std::fs::rename(&tmp_path, &final_path).map_err(|e| e.to_string())?;

    crate::debug_log::log(format!(
        "cache_drive_video: {} baixado ({} bytes)",
        file_id, offset
    ));

    // Disable faststart_in_place: ExoPlayer handles trailing moov fine on local files (asset://)
    // and the Rust rewrite might be corrupting some audio packets, causing PIPELINE_ERROR_DECODE.
    // faststart_in_place(&final_path);

    let _ = app.emit("video-download-progress", 1.0);

    Ok(final_path.to_string_lossy().to_string())
}

/// Rewrites an MP4 to "faststart" in place, logging the outcome. Never fails the
/// caller: on error we keep the original file and let playback proceed/fail.
fn faststart_in_place(path: &std::path::Path) {
    match crate::mp4_faststart::ensure_faststart(path) {
        Ok(true) => crate::debug_log::log("faststart: moov movido para o inicio do arquivo"),
        Ok(false) => {
            crate::debug_log::log("faststart: nao necessario (ja faststart ou nao aplicavel)")
        }
        Err(e) => crate::debug_log::log(format!(
            "faststart: falhou ({}) - usando arquivo original",
            e
        )),
    }
}
