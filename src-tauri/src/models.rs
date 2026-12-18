use crate::{
    gguf,
    launchers::{self, Launcher},
};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};
use tokio::sync::Mutex;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelConfig {
    pub ctx_size: u32,
    #[serde(default)]
    pub ctx_override: Option<u32>,
    #[serde(default)]
    pub vision_enabled: bool,
    pub gpu_layers: Option<i32>,
    pub extra_args: String,
}

impl Default for ModelConfig {
    fn default() -> Self {
        Self {
            ctx_size: 8192,
            ctx_override: None,
            vision_enabled: false,
            gpu_layers: None,
            extra_args: String::new(),
        }
    }
}

pub(crate) fn validate_ctx(ctx: Option<u32>, max_ctx: Option<u64>) -> Result<(), String> {
    let Some(ctx) = ctx else {
        return Ok(());
    };
    if ctx < 512 || ctx % 256 != 0 {
        return Err("El tamaño de contexto debe ser un múltiplo de 256 y al menos 512.".into());
    }
    if let Some(max_ctx) = max_ctx
        && u64::from(ctx) > max_ctx
    {
        return Err(format!("El tamaño de contexto máximo del modelo es {max_ctx}."));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelStatus {
    Off,
    Loading,
    On,
    Error,
}

impl ModelStatus {
    pub fn active(self) -> bool {
        matches!(self, Self::Loading | Self::On)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReasoningInfo {
    pub toggle: bool,
    pub levels: Vec<String>,
    pub default: Option<String>,
    #[serde(skip)]
    pub(crate) accepts_off: bool,
}

fn split_quoted(value: &str) -> Option<(&str, &str)> {
    let quote = value.chars().next().filter(|c| matches!(*c, '\'' | '"'))?;
    value[1..].split_once(quote)
}

fn detect_reasoning(template: &str) -> Option<ReasoningInfo> {
    const LEVEL_ORDER: [&str; 6] = ["minimal", "low", "medium", "high", "xhigh", "max"];
    let toggle = template.contains("enable_thinking");
    let mut levels = Vec::new();
    let mut accepts_off = false;
    if let Some(tuple) = template.lines().find_map(|line| {
        let (_, after_effort) = line.split_once("reasoning_effort")?;
        let (_, after_open) = after_effort.split_once("not in (")?;
        let (tuple, _) = after_open.split_once(')')?;
        Some(tuple)
    }) {
        let mut rest = tuple;
        while let Some(start) = rest.find(['\'', '"']) {
            let Some((level, after_quote)) = split_quoted(&rest[start..]) else {
                break;
            };
            if level == "off" {
                accepts_off = true;
            } else {
                levels.push(level.to_owned());
            }
            rest = after_quote;
        }
        levels.sort_by_key(|level| {
            LEVEL_ORDER
                .iter()
                .position(|&known| known == level.as_str())
                .unwrap_or(LEVEL_ORDER.len())
        });
    }

    if !toggle && levels.is_empty() {
        return template.contains("<think>").then(|| ReasoningInfo {
            toggle: false,
            levels,
            default: Some("on".into()),
            accepts_off,
        });
    }

    let default = template
        .match_indices("reasoning_effort if reasoning_effort is not none")
        .find_map(|(start, expression)| {
            let fallback = template[start + expression.len()..]
                .trim_start()
                .strip_prefix("else ")?
                .trim_start();
            let (level, _) = split_quoted(fallback)?;
            Some(level.to_owned())
        })
        .or_else(|| (toggle && levels.is_empty()).then(|| "on".into()));
    Some(ReasoningInfo {
        toggle,
        levels,
        default,
        accepts_off,
    })
}

#[derive(Clone, Default)]
struct ModelMetadata {
    reasoning: Option<ReasoningInfo>,
    max_ctx: Option<u64>,
    kv_elements_per_token: Option<gguf::KvElements>,
}

#[derive(Default)]
pub(crate) struct MetadataCache {
    entries: HashMap<PathBuf, (u64, SystemTime, ModelMetadata)>,
}

impl MetadataCache {
    fn get(&mut self, path: &Path) -> Option<ModelMetadata> {
        let metadata = std::fs::metadata(path).ok()?;
        let size = metadata.len();
        let modified = metadata.modified().ok();
        if let Some((cached_size, cached_time, metadata)) = self.entries.get(path)
            && size == *cached_size
            && modified == Some(*cached_time)
        {
            return Some(metadata.clone());
        }
        let header = gguf::metadata(path).ok()?;
        let metadata = ModelMetadata {
            reasoning: header.chat_template.as_deref().and_then(detect_reasoning),
            max_ctx: header.max_ctx,
            kv_elements_per_token: header.kv_elements_per_token,
        };
        if let Some(modified) = modified {
            self.entries
                .insert(path.to_owned(), (size, modified, metadata.clone()));
        }
        Some(metadata)
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VisionInfo {
    pub available: bool,
    pub mmproj_path: Option<String>,
    pub from_script: bool,
    pub active: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub parts: usize,
    pub folder: String,
    pub status: ModelStatus,
    pub busy: bool,
    pub port: Option<u16>,
    pub ctx_size: Option<u64>,
    #[serde(default)]
    pub max_ctx: Option<u64>,
    #[serde(default)]
    pub script_ctx: Option<u64>,
    #[serde(default)]
    pub kv_bytes_per_token: Option<f64>,
    pub error: Option<String>,
    pub config: ModelConfig,
    #[serde(default)]
    pub reasoning: Option<ReasoningInfo>,
    #[serde(default)]
    pub vision: VisionInfo,
    #[serde(default)]
    pub launcher: Option<Launcher>,
    #[serde(default)]
    pub external: bool,
}

pub type Configs = HashMap<String, ModelConfig>;

pub fn display_path(path: &Path) -> String {
    let path = path.to_string_lossy();
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else {
        path.strip_prefix(r"\\?\").unwrap_or(&path).to_owned()
    }
}

fn model_id(absolute_path: &str) -> String {
    hex::encode(&Sha1::digest(absolute_path.to_lowercase().as_bytes())[..6])
}

fn split_stem(stem: &str) -> Option<(&str, usize, usize)> {
    let (prefix, total) = stem.rsplit_once("-of-")?;
    let (name, part) = prefix.rsplit_once('-')?;
    if part.len() != 5
        || total.len() != 5
        || !part
            .bytes()
            .chain(total.bytes())
            .all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let part = part.parse().ok()?;
    let total = total.parse().ok()?;
    (part > 0 && part <= total).then_some((name, part, total))
}

fn scan_dir(dir: &Path, depth: u8, files: &mut Vec<(PathBuf, u64)>, scripts: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() && depth < 4 {
            scan_dir(&path, depth + 1, files, scripts);
        } else if kind.is_file()
            && path.extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat")
            })
        {
            scripts.push(path);
        } else if kind.is_file()
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("gguf"))
            && let Ok(metadata) = entry.metadata()
        {
            files.push((path, metadata.len()));
        }
    }
}

fn projector_match_name(stem: &str) -> String {
    let stem = stem.to_lowercase().replace("mmproj", "");
    let parts: Vec<_> = stem
        .split(['-', '_'])
        .filter(|part| !part.is_empty())
        .take_while(|part| {
            let quant = part.strip_prefix("iq").or_else(|| part.strip_prefix('q'));
            !quant.is_some_and(|bits| bits.starts_with(|c: char| c.is_ascii_digit()))
                && !matches!(*part, "ud" | "f16" | "bf16" | "f32")
        })
        .collect();
    parts.join("-")
}

fn associate_mmproj(model_dir: &Path, name: &str, projectors: &[PathBuf]) -> Option<String> {
    let name = projector_match_name(name);
    projectors
        .iter()
        .filter(|path| path.starts_with(model_dir))
        .filter_map(|path| {
            let stem = path.file_stem()?.to_string_lossy();
            let candidate = projector_match_name(&stem);
            let common = name
                .chars()
                .zip(candidate.chars())
                .take_while(|(left, right)| left == right)
                .count();
            Some((std::cmp::Reverse(common), stem.to_lowercase(), path))
        })
        .min()
        .map(|(_, _, path)| display_path(path))
}

fn is_mmproj(stem: &str) -> bool {
    stem.to_ascii_lowercase().contains("mmproj")
}

#[derive(Default)]
struct Parts {
    first: Option<PathBuf>,
    size_bytes: u64,
    count: usize,
}

fn group_files(
    files: Vec<(PathBuf, u64)>,
    folder: &str,
    metadata_cache: &mut MetadataCache,
    launchers: &HashMap<String, Launcher>,
) -> Vec<ModelInfo> {
    let mut groups = BTreeMap::<(PathBuf, String, usize), Parts>::new();
    let mut projectors = Vec::new();
    for (path, size) in files {
        let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        if is_mmproj(stem) {
            projectors.push(path);
            continue;
        }
        let (name, part, total) = split_stem(stem).unwrap_or((stem, 1, 0));
        let group = groups
            .entry((
                path.parent().unwrap_or(Path::new("")).to_owned(),
                name.into(),
                total,
            ))
            .or_default();
        group.size_bytes += size;
        group.count += 1;
        if part == 1 {
            group.first = Some(path);
        }
    }

    groups
        .into_iter()
        .filter_map(|((dir, name, _), group)| {
            let first = group.first?;
            let path = display_path(&first);
            let metadata = metadata_cache.get(&first).unwrap_or_default();
            let launcher = launchers.get(&launchers::normalize_path(&path)).cloned();
            let script_ctx = launcher.as_ref().and_then(Launcher::script_ctx);
            let script_mmproj = launcher.as_ref().and_then(Launcher::script_mmproj);
            let from_script = script_mmproj.is_some();
            let mmproj_path =
                script_mmproj.or_else(|| associate_mmproj(&dir, &name, &projectors));
            let vision = VisionInfo {
                available: mmproj_path.is_some(),
                mmproj_path,
                from_script,
                active: false,
            };
            let kv_bytes_per_token = metadata.kv_elements_per_token.and_then(|elements| {
                let args = launcher
                    .as_ref()
                    .map_or(&[][..], |launcher| launcher.args.as_slice());
                let (key_bytes, value_bytes) = launchers::cache_element_bytes(args)?;
                Some(elements.key as f64 * key_bytes + elements.value as f64 * value_bytes)
            });
            Some(ModelInfo {
                id: model_id(&path),
                name,
                path,
                size_bytes: group.size_bytes,
                parts: group.count,
                folder: folder.into(),
                status: ModelStatus::Off,
                busy: false,
                port: None,
                ctx_size: None,
                max_ctx: metadata.max_ctx,
                script_ctx,
                kv_bytes_per_token,
                error: None,
                config: ModelConfig::default(),
                reasoning: metadata.reasoning,
                vision,
                launcher,
                external: false,
            })
        })
        .collect()
}

pub(crate) async fn discover(
    dirs: Vec<String>,
    metadata_cache: Arc<Mutex<MetadataCache>>,
) -> Result<Vec<ModelInfo>, String> {
    tokio::task::spawn_blocking(move || {
        let mut models = HashMap::new();
        let mut scripts = Vec::new();
        let mut roots = Vec::new();
        for dir in dirs {
            let Ok(root) = std::fs::canonicalize(dir) else {
                continue;
            };
            let mut files = Vec::new();
            scan_dir(&root, 0, &mut files, &mut scripts);
            roots.push((root, files));
        }
        let (launchers, adapters) = launchers::discover(scripts);
        let mut metadata_cache = metadata_cache.blocking_lock();
        for (root, mut files) in roots {
            files.retain(|(path, _)| {
                path.file_stem()
                    .and_then(|stem| stem.to_str())
                    .is_some_and(is_mmproj)
                    || (!adapters.contains(&launchers::normalize_path(&display_path(path)))
                        && !gguf::is_adapter(path))
            });
            for model in group_files(files, &display_path(&root), &mut metadata_cache, &launchers) {
                models.entry(model.id.clone()).or_insert(model);
            }
        }
        let mut models: Vec<_> = models.into_values().collect();
        sort_models(&mut models);
        models
    })
    .await
    .map_err(|error| error.to_string())
}

pub fn sort_models(models: &mut [ModelInfo]) {
    models.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a.id.cmp(&b.id))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn associates_projectors_by_folder_prefix_and_alphabetical_order() {
        let projectors = [
            PathBuf::from("a/mmproj-Other.gguf"),
            PathBuf::from("a/mmproj-Modelo-Z.gguf"),
            PathBuf::from("a/sub/mmproj-Modelo-A.gguf"),
            PathBuf::from("b/mmproj-Modelo.gguf"),
        ];
        assert_eq!(
            associate_mmproj(Path::new("a"), "Modelo-Q4_K_M", &projectors),
            Some(display_path(&projectors[2]))
        );
        assert_eq!(
            associate_mmproj(Path::new("b"), "Unrelated", &projectors),
            Some(display_path(&projectors[3]))
        );
        assert_eq!(associate_mmproj(Path::new("c"), "Modelo", &projectors), None);
    }

    #[test]
    fn script_projector_takes_precedence_and_stays_out_of_model_list() {
        let path = PathBuf::from("a/Modelo.gguf");
        let launcher = Launcher {
            source: display_path(Path::new("scripts/start.cmd")),
            exe: "llama-server".into(),
            args: vec!["-mm=vision.gguf".into()],
            port: None,
        };
        let launchers = HashMap::from([(launchers::normalize_path(&display_path(&path)), launcher)]);
        let files = vec![(path, 100), (PathBuf::from("a/mmproj-Modelo.gguf"), 10)];
        let models = group_files(files, "root", &mut MetadataCache::default(), &launchers);
        assert_eq!(models.len(), 1);
        assert_eq!(
            models[0].vision,
            VisionInfo {
                available: true,
                mmproj_path: Some(display_path(&Path::new("scripts").join("vision.gguf"))),
                from_script: true,
                active: false,
            }
        );
    }

    #[test]
    fn older_configs_default_to_no_context_override() {
        let config: ModelConfig = serde_json::from_value(serde_json::json!({
            "ctxSize": 8192,
            "gpuLayers": null,
            "extraArgs": ""
        }))
        .unwrap();
        assert_eq!(config, ModelConfig::default());
        assert_eq!(
            serde_json::to_value(config).unwrap().get("ctxOverride"),
            Some(&serde_json::Value::Null)
        );
    }

    #[test]
    fn validates_context_override() {
        assert!(validate_ctx(None, Some(256)).is_ok());
        assert!(validate_ctx(Some(512), Some(512)).is_ok());
        assert!(validate_ctx(Some(131072), None).is_ok());
        assert!(validate_ctx(Some(256), None).is_err());
        assert!(validate_ctx(Some(513), None).is_err());
        assert!(validate_ctx(Some(8192), Some(4096)).is_err());
        assert!(validate_ctx(Some(131072), Some(u64::from(u32::MAX) + 1)).is_ok());
    }

    #[test]
    fn detects_thinking_toggle_levels_and_default() {
        let template = r#"
{%- set enable_thinking = enable_thinking | default(none) -%}
{%- set reasoning_effort = reasoning_effort | default(none) -%}
{%- if reasoning_effort is not none and reasoning_effort not in ('xhigh', 'high', 'low', 'off') -%}
{%- if enable_thinking is none -%}
    {%- set effort = reasoning_effort if reasoning_effort is not none else 'high' -%}
"#;
        let info = detect_reasoning(template).unwrap();
        assert!(info.toggle);
        assert!(info.accepts_off);
        assert_eq!(info.levels, ["low", "high", "xhigh"]);
        assert_eq!(info.default.as_deref(), Some("high"));
        assert_eq!(
            serde_json::to_value(info).unwrap(),
            serde_json::json!({"toggle": true, "levels": ["low", "high", "xhigh"], "default": "high"})
        );
    }

    #[test]
    fn detects_mini_toggle() {
        let template = "{%- if enable_thinking is defined and enable_thinking is false %}\n<think>";
        let info = detect_reasoning(template).unwrap();
        assert!(info.toggle);
        assert!(!info.accepts_off);
        assert!(info.levels.is_empty());
        assert_eq!(info.default.as_deref(), Some("on"));
    }

    #[test]
    fn detects_no_reasoning() {
        assert_eq!(detect_reasoning("{{ message.content }}"), None);
    }

    #[test]
    fn detects_always_on_reasoning() {
        let info = detect_reasoning("<think>").unwrap();
        assert!(!info.toggle);
        assert!(!info.accepts_off);
        assert!(info.levels.is_empty());
        assert_eq!(info.default.as_deref(), Some("on"));
    }

    #[test]
    fn groups_split_files_and_derives_name() {
        let files = vec![
            (PathBuf::from("a/Modelo-00002-of-00002.gguf"), 20),
            (PathBuf::from("a/Modelo-00001-of-00002.gguf"), 10),
            (PathBuf::from("a/Plain.GGUF"), 4),
            (PathBuf::from("b/Modelo-00002-of-00002.gguf"), 99),
        ];
        let models = group_files(files, "root", &mut MetadataCache::default(), &HashMap::new());
        assert_eq!(models.len(), 2);
        let base = models.iter().find(|model| model.name == "Modelo").unwrap();
        assert_eq!((base.size_bytes, base.parts), (30, 2));
        assert!(base.path.ends_with("Modelo-00001-of-00002.gguf"));
        assert_eq!(
            serde_json::to_value(base).unwrap().get("kvBytesPerToken"),
            Some(&serde_json::Value::Null)
        );
        assert!(
            models
                .iter()
                .any(|model| model.name == "Plain" && model.parts == 1)
        );
    }

    #[test]
    fn id_is_stable_and_case_insensitive() {
        let id = model_id("C:/Models/Test.GGUF");
        assert_eq!(id, model_id("c:/models/test.gguf"));
        assert_eq!(id.len(), 12);
        assert_ne!(id, model_id("c:/other/test.gguf"));
    }
}
