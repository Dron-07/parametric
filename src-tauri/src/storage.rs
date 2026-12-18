use crate::process::detect_llama_server;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::{fs, io::AsyncWriteExt};

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub llama_server_path: String,
    pub model_dirs: Vec<String>,
    pub base_port: u16,
    pub api_port: u16,
}

impl Settings {
    pub async fn initial() -> Self {
        let mut model_dirs = Vec::new();
        if let Some(home) = std::env::var_os("USERPROFILE") {
            for dir in ["models", "modelos"] {
                let path = PathBuf::from(&home).join(dir);
                if fs::metadata(&path)
                    .await
                    .is_ok_and(|metadata| metadata.is_dir())
                {
                    model_dirs.push(path.to_string_lossy().into_owned());
                }
            }
        }
        Self {
            llama_server_path: detect_llama_server()
                .await
                .unwrap_or_else(|| "llama-server".into()),
            model_dirs,
            base_port: 8081,
            api_port: 47821,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiFile {
    pub port: u16,
    pub token: String,
}

pub fn new_token() -> String {
    hex::encode(rand::random::<[u8; 32]>())
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub async fn read<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    match fs::read(path).await {
        Ok(data) => serde_json::from_slice(&data)
            .map(Some)
            .map_err(|error| format!("{}: {error}", path.display())),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

pub async fn write<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?;
    let tmp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let result = async {
        let mut file = fs::File::create(&tmp).await?;
        file.write_all(&bytes).await?;
        file.sync_all().await?;
        drop(file);
        fs::rename(&tmp, path).await
    }
    .await;
    if let Err(error) = result {
        let _ = fs::remove_file(&tmp).await;
        return Err(format!("{}: {error}", path.display()));
    }
    Ok(())
}

/// Guarda api.json en la carpeta de datos y, además, en `%USERPROFILE%\.myai`,
/// una ruta estable que Windows no redirige (AppData puede verse distinto
/// según desde dónde se lance cada programa). El conector MCP lee de ahí.
pub async fn write_api(dir: &Path, api: &ApiFile) -> Result<(), String> {
    write(&dir.join("api.json"), api).await?;
    if let Some(home) = std::env::var_os("USERPROFILE") {
        let stable = PathBuf::from(home).join(".myai");
        if fs::create_dir_all(&stable).await.is_ok() {
            let _ = write(&stable.join("api.json"), api).await;
        }
    }
    Ok(())
}

pub async fn initialize(dir: &Path) -> Result<(), String> {
    for subdir in ["chats", "logs"] {
        fs::create_dir_all(dir.join(subdir))
            .await
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}
