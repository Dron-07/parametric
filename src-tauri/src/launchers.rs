use crate::models::display_path;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::{Component, Path, PathBuf, Prefix},
};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Launcher {
    pub source: String,
    pub exe: String,
    pub args: Vec<String>,
    pub port: Option<u16>,
}

fn is_ctx_flag(flag: &str) -> bool {
    matches!(flag, "-c" | "--ctx-size" | "--ctx_size")
}

fn is_mmproj_flag(flag: &str) -> bool {
    matches!(flag, "--mmproj" | "-mm")
}

pub(crate) fn apply_mmproj(args: Vec<String>, path: Option<&str>) -> Vec<String> {
    let Some(path) = path else {
        return args;
    };
    let mut args = args.into_iter().peekable();
    let mut updated = Vec::new();
    while let Some(arg) = args.next() {
        let (flag, inline) = split_option(&arg);
        if is_mmproj_flag(flag) {
            if inline.is_none() {
                args.next_if(|value| !value.starts_with('-'));
            }
        } else {
            updated.push(arg);
        }
    }
    updated.extend(["--mmproj".to_owned(), path.to_owned()]);
    updated
}

fn split_option(arg: &str) -> (&str, Option<&str>) {
    arg.split_once('=')
        .map_or((arg, None), |(flag, value)| (flag, Some(value)))
}

pub(crate) fn cache_element_bytes(args: &[String]) -> Option<(f64, f64)> {
    let bytes_for = |short: &str, long: &str| {
        let value = args
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, arg)| {
                let (flag, inline) = split_option(arg);
                (flag == short || flag == long)
                    .then(|| inline.or_else(|| args.get(index + 1).map(String::as_str)))
            })
            .unwrap_or(Some("f16"))?;
        match value {
            "f32" => Some(4.0),
            "f16" | "bf16" => Some(2.0),
            "q8_0" => Some(1.0625),
            "q5_1" => Some(0.75),
            "q5_0" => Some(0.6875),
            "q4_1" => Some(0.625),
            "q4_0" => Some(0.5625),
            _ => None,
        }
    };
    Some((
        bytes_for("-ctk", "--cache-type-k")?,
        bytes_for("-ctv", "--cache-type-v")?,
    ))
}

pub fn normalize_path(path: &str) -> String {
    normalize_windows_path(&path.to_lowercase())
}

fn normalize_windows_path(path: &str) -> String {
    let path = path.replace('/', "\\");
    let unc;
    let path = if path
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(r"\\?\unc\"))
    {
        let rest = &path[8..];
        unc = format!(r"\\{rest}");
        &unc
    } else {
        path.strip_prefix(r"\\?\").unwrap_or(&path)
    };
    let (prefix, rest, protected) = if let Some(rest) = path.strip_prefix(r"\\") {
        (r"\\", rest, 2)
    } else if path.as_bytes().get(1..3) == Some(b":\\") {
        (&path[..3], &path[3..], 0)
    } else if let Some(rest) = path.strip_prefix('\\') {
        (r"\", rest, 0)
    } else {
        ("", path, 0)
    };
    let mut parts = Vec::new();
    for part in rest.split('\\') {
        match part {
            "" | "." => {}
            ".." if parts.len() > protected && parts.last() != Some(&"..") => {
                parts.pop();
            }
            ".." if !prefix.is_empty() => {}
            _ => parts.push(part),
        }
    }
    format!("{prefix}{}", parts.join("\\"))
}

impl Launcher {
    pub fn folder(&self) -> &Path {
        Path::new(&self.source)
            .parent()
            .expect("absolute launcher path")
    }

    pub fn resolve_model_path(&self, value: &str) -> String {
        normalize_path(&display_path(&self.folder().join(value)))
    }

    pub fn script_ctx(&self) -> Option<u64> {
        options(&self.args)
            .filter(|(flag, _)| is_ctx_flag(flag))
            .last()
            .and_then(|(_, value)| value.parse().ok())
    }

    pub fn script_mmproj(&self) -> Option<String> {
        let (_, value) = options(&self.args)
            .filter(|(flag, value)| {
                is_mmproj_flag(flag) && !value.is_empty() && !value.starts_with('-')
            })
            .last()?;
        Some(display_path(&self.folder().join(value)))
    }

    pub fn launch_args(&self, ctx_override: Option<u32>) -> Vec<String> {
        let mut args = self.args.iter().map(String::as_str).peekable();
        let mut retained = Vec::new();
        let ctx_override = ctx_override.map(|ctx| ctx.to_string());
        let mut replaced_ctx = false;
        while let Some(arg) = args.next() {
            let (flag, inline_value) = split_option(arg);
            if is_ctx_flag(flag) && let Some(ctx) = &ctx_override {
                replaced_ctx = true;
                if inline_value.is_some() {
                    retained.push(format!("{flag}={ctx}"));
                } else {
                    args.next_if(|value| !value.starts_with('-') || value.parse::<i64>().is_ok());
                    retained.push(flag.to_owned());
                    retained.push(ctx.clone());
                }
                continue;
            }
            match flag {
                "--port" | "--host" => {
                    if inline_value.is_none() {
                        args.next();
                    }
                }
                "--lora-scaled" | "--control-vector-scaled" => {
                    if let Some(value) = inline_value {
                        let value = self.relative_scaled_paths(value);
                        retained.push(format!("{flag}={value}"));
                    } else {
                        retained.push(flag.to_owned());
                        if let Some(value) = args.next_if(|value| !value.starts_with("--")) {
                            retained.push(self.relative_scaled_paths(value));
                        }
                    }
                }
                _ => retained.push(arg.to_owned()),
            }
        }
        if !replaced_ctx && let Some(ctx) = ctx_override {
            retained.extend(["-c".to_owned(), ctx]);
        }
        retained
    }

    fn relative_scaled_paths(&self, value: &str) -> String {
        let folder = normalize_windows_path(&self.folder().to_string_lossy());
        value
            .split(',')
            .map(|item| {
                let Some((path, scale)) = item
                    .rsplit_once(':')
                    .filter(|(_, scale)| scale.parse::<f32>().is_ok())
                else {
                    return item.to_owned();
                };
                relative_adapter_path(Path::new(&folder), path)
                    .map_or_else(|| item.to_owned(), |relative| format!("{relative}:{scale}"))
            })
            .collect::<Vec<_>>()
            .join(",")
    }
}

fn relative_adapter_path(folder: &Path, path: &str) -> Option<String> {
    let normalized = normalize_windows_path(path);
    let path = Path::new(&normalized);
    if !path.is_absolute() || !folder.is_absolute() {
        return None;
    }

    let folder: Vec<_> = folder.components().collect();
    let path: Vec<_> = path.components().collect();
    let common = folder
        .iter()
        .zip(&path)
        .take_while(|(left, right)| {
            left.as_os_str().to_string_lossy().to_lowercase()
                == right.as_os_str().to_string_lossy().to_lowercase()
        })
        .count();
    let same_drive = common >= 2
        && matches!(folder[0], Component::Prefix(prefix) if matches!(prefix.kind(), Prefix::Disk(_)));
    if common != folder.len() && !same_drive {
        return None;
    }

    let parts: Vec<_> = (common..folder.len())
        .map(|_| "..")
        .chain(path[common..].iter().map(|part| {
            part.as_os_str().to_str().expect("path normalized from UTF-8")
        }))
        .collect();
    Some(if parts.is_empty() {
        ".".to_owned()
    } else {
        parts.join("\\")
    })
}

fn expand(line: &str, script_dir: &str, env: &HashMap<String, String>) -> String {
    let mut expanded = String::new();
    let mut rest = line;
    while let Some((before, after)) = rest.split_once('%') {
        expanded.push_str(before);
        if after
            .get(..4)
            .is_some_and(|s| s.eq_ignore_ascii_case("~dp0"))
        {
            expanded.push_str(script_dir);
            rest = &after[4..];
        } else if let Some((name, tail)) = after.split_once('%') {
            if let Some(value) = env.get(&name.to_uppercase()) {
                expanded.push_str(value);
            } else {
                expanded.push('%');
                expanded.push_str(name);
                expanded.push('%');
            }
            rest = tail;
        } else {
            expanded.push('%');
            rest = after;
            break;
        }
    }
    expanded.push_str(rest);
    expanded
}

fn tokenize(line: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut token = String::new();
    let mut started = false;
    let mut quoted = false;
    for ch in line.chars() {
        if ch == '"' {
            quoted = !quoted;
            started = true;
        } else if !quoted && matches!(ch, ' ' | '\t') {
            if started {
                args.push(std::mem::take(&mut token));
                started = false;
            }
        } else {
            token.push(ch);
            started = true;
        }
    }
    if started {
        args.push(token);
    }
    args
}

fn options(args: &[String]) -> impl Iterator<Item = (&str, &str)> {
    args.iter().enumerate().filter_map(|(index, arg)| {
        if !arg.starts_with('-') {
            return None;
        }
        let (flag, inline) = split_option(arg);
        let value = inline.or_else(|| args.get(index + 1).map(String::as_str))?;
        Some((flag, value))
    })
}

fn parse(path: &Path, script: &str, env: &HashMap<String, String>) -> Option<Launcher> {
    let source = display_path(path);
    let parent = display_path(path.parent()?);
    let script_dir = format!("{}\\", parent.trim_end_matches(['\\', '/']));
    let mut line = String::new();
    for physical in script.trim_start_matches('\u{feff}').lines() {
        if let Some(part) = physical.trim_end().strip_suffix('^') {
            line.push_str(part);
            continue;
        }
        line.push_str(physical);
        let expanded = expand(&line, &script_dir, env);
        line.clear();
        let mut tokens = tokenize(expanded.trim_start().trim_start_matches('@')).into_iter();
        let Some(exe) = tokens.next() else {
            continue;
        };
        let lower = exe.to_ascii_lowercase();
        if matches!(lower.as_str(), "rem" | "echo" | "title" | "start" | "pause")
            || !lower.ends_with("llama-server.exe")
        {
            continue;
        }
        let args: Vec<_> = tokens.collect();
        let port = options(&args)
            .filter(|(flag, _)| *flag == "--port")
            .last()
            .and_then(|(_, value)| value.parse().ok());
        return Some(Launcher {
            source,
            exe,
            args,
            port,
        });
    }
    None
}

fn scaled_path(value: &str) -> &str {
    match value.rfind(':') {
        Some(index) if index >= 2 => &value[..index],
        _ => value,
    }
}

pub fn discover(mut scripts: Vec<PathBuf>) -> (HashMap<String, Launcher>, HashSet<String>) {
    scripts.sort_by_cached_key(|path| {
        let source = display_path(path);
        (source.to_lowercase(), source)
    });
    let env = std::env::vars_os()
        .map(|(name, value)| {
            (
                name.to_string_lossy().to_uppercase(),
                value.to_string_lossy().into_owned(),
            )
        })
        .collect();
    let mut launchers = HashMap::new();
    let mut adapters = HashSet::new();
    for path in scripts {
        let Ok(script) = std::fs::read(path.as_path()) else {
            continue;
        };
        let Some(launcher) = parse(&path, &String::from_utf8_lossy(&script), &env) else {
            continue;
        };
        let mut model = None;
        for (flag, value) in options(&launcher.args) {
            let adapter = match flag {
                "-m" | "--model" => {
                    model = Some(launcher.resolve_model_path(value));
                    continue;
                }
                "--lora-scaled" | "--control-vector-scaled" => scaled_path(value),
                "--lora" | "--mmproj" | "-mm" | "--model-draft" | "-md" | "--control-vector" => {
                    value
                }
                _ => continue,
            };
            adapters.insert(launcher.resolve_model_path(adapter));
        }
        if let Some(model) = model {
            launchers.entry(model).or_insert(launcher);
        }
    }
    (launchers, adapters)
}

#[cfg(test)]
mod context_tests {
    use super::*;

    pub(super) fn launcher(args: &[&str]) -> Launcher {
        Launcher {
            source: String::new(),
            exe: "llama-server.exe".into(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            port: None,
        }
    }

    #[test]
    fn replaces_separate_and_inline_context_values() {
        assert_eq!(
            launcher(&["-c", "32768", "--jinja"]).launch_args(Some(4096)),
            ["-c", "4096", "--jinja"]
        );
        assert_eq!(
            launcher(&["--ctx-size=8192"]).launch_args(Some(4096)),
            ["--ctx-size=4096"]
        );
    }

    #[test]
    fn appends_context_only_when_requested() {
        assert_eq!(
            launcher(&["--jinja"]).launch_args(Some(4096)),
            ["--jinja", "-c", "4096"]
        );
        let launcher = launcher(&["-c", "32768", "--jinja"]);
        assert_eq!(launcher.launch_args(None), launcher.args);
    }

    #[test]
    fn reads_script_context() {
        for args in [
            &["-c", "32768"][..],
            &["--ctx-size", "32768"],
            &["--ctx_size", "32768"],
            &["--ctx-size=32768"],
        ] {
            assert_eq!(launcher(args).script_ctx(), Some(32768));
        }
        assert_eq!(
            launcher(&["-c", "4096", "--ctx_size=8192"]).script_ctx(),
            Some(8192)
        );
        assert_eq!(launcher(&["--jinja"]).script_ctx(), None);
        assert_eq!(launcher(&["-c", "invalid"]).script_ctx(), None);
    }

    #[test]
    fn reads_cache_element_sizes() {
        for args in [
            &["-ctk", "q8_0", "-ctv", "f16"][..],
            &["--cache-type-k", "q8_0", "--cache-type-v", "f16"],
            &["--cache-type-k=q8_0", "--cache-type-v=f16"],
            &["-ctk=q8_0"],
        ] {
            assert_eq!(
                cache_element_bytes(&launcher(args).args),
                Some((1.0625, 2.0))
            );
        }
        assert_eq!(cache_element_bytes(&[]), Some((2.0, 2.0)));
        assert_eq!(
            cache_element_bytes(&launcher(&["-ctv=q8_0", "--cache-type-v=q4_0"]).args),
            Some((2.0, 0.5625))
        );
        assert_eq!(
            cache_element_bytes(&launcher(&["-ctk", "unknown"]).args),
            None
        );
        assert_eq!(
            cache_element_bytes(&launcher(&["-ctv=f16", "-ctv"]).args),
            None
        );
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::{env, fs};
    use super::context_tests::launcher;

    #[tokio::test]
    async fn discovers_spec_launchers_and_hides_dense_only_adapter() {
        struct TestDir(PathBuf);
        impl Drop for TestDir {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        struct LocalAppData(Option<std::ffi::OsString>);
        impl Drop for LocalAppData {
            fn drop(&mut self) {
                // Windows permits environment updates from multithreaded programs.
                unsafe {
                    if let Some(value) = &self.0 {
                        env::set_var("LOCALAPPDATA", value);
                    } else {
                        env::remove_var("LOCALAPPDATA");
                    }
                }
            }
        }

        let dir = TestDir(env::temp_dir().join(format!("launcher test {}", uuid::Uuid::new_v4())));
        let models = dir.0.join("models");
        let modelos = dir.0.join("modelos");
        let plus = models.join("Modelo-35B-Plus");
        let base = models.join("Modelo-35B");
        for folder in [&modelos, &plus, &base] {
            fs::create_dir_all(folder).unwrap();
        }
        let mini_model = modelos.join("Mini-3B-Q4_K_M.gguf");
        let plus_model = plus.join("Modelo-35B-Plus-IQ4_XS.gguf");
        let dense = plus.join("Modelo-35B-Plus-V2-DenseOnly.gguf");
        let base_model = base.join("Modelo-35B-UD-Q4_K_M-00001-of-00002.gguf");
        for path in [&mini_model, &plus_model, &dense, &base_model] {
            fs::write(path, b"").unwrap();
        }
        fs::write(
            base.join("Modelo-35B-UD-Q4_K_M-00002-of-00002.gguf"),
            b"",
        )
        .unwrap();
        fs::write(modelos.join("Mini-chat.cmd"), r#"rem %USERPROFILE%\modelos\Mini-chat.cmd
start "" http://localhost:8080
"%~dp0llama-cuda\llama-server.exe" -m "%~dp0Mini-3B-Q4_K_M.gguf" -ngl 99 -fa on -c 16384 -ctk q8_0 -ctv q8_0 -np 1 --jinja --port 8080
"#).unwrap();
        fs::write(
            plus.join("Iniciar Modelo Plus.cmd"),
            r#"rem %USERPROFILE%\models\Modelo-35B-Plus\Iniciar Modelo Plus.cmd
"%LOCALAPPDATA%\llama.cpp\b13059\llama-server.exe" ^
  -m "%~dp0Modelo-35B-Plus-IQ4_XS.gguf" ^
  --lora-scaled "%~dp0Modelo-35B-Plus-V2-DenseOnly.gguf:1.5" ^
  --lazy-mode auto -ngl 99 --cpu-moe --fit off ^
  -ot "token_embd\.weight=CPU" ^
  -t 6 -c 32768 -np 1 -ctk q8_0 -ctv q8_0 --flash-attn on ^
  --alias modelo-35b --host 127.0.0.1 --port 8080 ^
  --temp 0.7 --top-p 0.85 --top-k 20 --min-p 0.05
pause
"#,
        )
        .unwrap();
        fs::write(base.join("Iniciar Modelo.cmd"), r#"rem %USERPROFILE%\models\Modelo-35B\Iniciar Modelo.cmd
"%LOCALAPPDATA%\llama.cpp\b13059\llama-server.exe" -m "%~dp0Modelo-35B-UD-Q4_K_M-00001-of-00002.gguf" --load-mode mmap --lazy-mode on -t 6 -c 32768 -np 1 --cache-ram 1024 --alias modelo-35b --host 127.0.0.1 --port 8080 --temp 1.0 --top-p 0.95 --top-k 20 --min-p 0.0
"#).unwrap();

        let env_guard = LocalAppData(env::var_os("LOCALAPPDATA"));
        let app_data = dir.0.join("App Data");
        unsafe { env::set_var("LOCALAPPDATA", &app_data) };
        let found = crate::models::discover(
            vec![display_path(&models), display_path(&modelos)],
            Default::default(),
        )
        .await
        .unwrap();
        drop(env_guard);

        assert_eq!(found.len(), 3);
        let launcher_for = |path: &Path| {
            let expected = normalize_path(&display_path(path));
            let model = found
                .iter()
                .find(|m| normalize_path(&m.path) == expected)
                .unwrap();
            let launcher = model.launcher.as_ref().unwrap();
            assert_eq!(launcher.port, Some(8080));
            assert_eq!(launcher.args[0], "-m");
            assert_eq!(normalize_path(&launcher.args[1]), expected);
            launcher
        };
        let mini = launcher_for(&mini_model);
        assert_eq!(
            normalize_path(&mini.exe),
            normalize_path(&display_path(&modelos.join(r"llama-cuda\llama-server.exe")))
        );
        assert_eq!(
            mini.args[2..],
            [
                "-ngl", "99", "-fa", "on", "-c", "16384", "-ctk", "q8_0", "-ctv", "q8_0", "-np",
                "1", "--jinja", "--port", "8080"
            ]
        );
        let exe = display_path(&app_data.join(r"llama.cpp\b13059\llama-server.exe"));
        let plus = launcher_for(&plus_model);
        assert_eq!(plus.exe, exe);
        assert_eq!(plus.args[2], "--lora-scaled");
        assert!(plus.args[3].ends_with(r"\Modelo-35B-Plus-V2-DenseOnly.gguf:1.5"));
        assert_eq!(
            normalize_path(scaled_path(&plus.args[3])),
            normalize_path(&display_path(&dense))
        );
        let args = plus.launch_args(None);
        assert_eq!(&args[..3], &plus.args[..3]);
        assert_eq!(args[3], "Modelo-35B-Plus-V2-DenseOnly.gguf:1.5");
        assert!(
            !args.iter()
                .any(|arg| matches!(arg.as_str(), "--host" | "127.0.0.1" | "--port" | "8080"))
        );
        assert!(
            plus
                .args
                .iter()
                .any(|arg| arg == r"token_embd\.weight=CPU")
        );
        assert_eq!(plus.args.last().unwrap(), "0.05");
        assert_eq!(scaled_path(r"C:\models\x.gguf:1.5"), r"C:\models\x.gguf");
        assert_eq!(scaled_path(r"C:\models\x.gguf"), r"C:\models\x.gguf");
        let base = launcher_for(&base_model);
        assert_eq!(base.exe, exe);
        assert_eq!(
            &base.args[2..6],
            ["--load-mode", "mmap", "--lazy-mode", "on"]
        );
        assert_eq!(base.args.last().unwrap(), "0.0");
    }

    #[test]
    fn expands_case_insensitively_and_removes_inline_binding_flags() {
        let path = Path::new(r"C:\Models\Run.bat");
        let script = r#"@echo off
%llama_exe% --model "%~DP0sub\..\x.gguf" --host=0.0.0.0 --port=9000 --temp 0.5 --alias "%UNKNOWN%"
"#;
        let env = HashMap::from([("LLAMA_EXE".into(), "llama-server.EXE".into())]);
        let launcher = parse(path, script, &env).unwrap();
        assert_eq!(launcher.port, Some(9000));
        assert_eq!(normalize_path(&launcher.args[1]), r"c:\models\x.gguf");
        assert_eq!(
            launcher.launch_args(None),
            [
                "--model",
                r"C:\Models\sub\..\x.gguf",
                "--temp",
                "0.5",
                "--alias",
                "%UNKNOWN%"
            ]
            .map(str::to_owned)
        );
    }

    #[test]
    fn rewrites_scaled_paths_in_both_argument_forms() {
        let script = r#"llama-server.exe --lora-scaled "c:/models/sub/../Nested/A.gguf:1.5,C:\Models-archive\B.gguf:-0.5,C:\Models\Bad.gguf:invalid,D:\Models\Other.gguf:2,local.gguf:1" --control-vector-scaled="C:\MODELS\Vector.gguf:2e-1,C:\Shared\Vector.gguf:1" --host 127.0.0.1 --port 8080"#;
        let launcher = parse(Path::new(r"C:\Models\Run.bat"), script, &HashMap::new()).unwrap();

        assert_eq!(
            launcher.launch_args(None),
            [
                "--lora-scaled",
                r"Nested\A.gguf:1.5,..\Models-archive\B.gguf:-0.5,C:\Models\Bad.gguf:invalid,D:\Models\Other.gguf:2,local.gguf:1",
                r"--control-vector-scaled=Vector.gguf:2e-1,..\Shared\Vector.gguf:1",
            ]
            .map(str::to_owned)
        );
    }

    #[test]
    fn injects_or_replaces_mmproj_args() {
        for args in [
            launcher(&["--jinja"]).args,
            launcher(&["--mmproj", "old.gguf", "--jinja"]).args,
            launcher(&["--jinja", "-mm=old.gguf"]).args,
        ] {
            assert_eq!(apply_mmproj(args.clone(), None), args);
            assert_eq!(
                apply_mmproj(args, Some("new.gguf")),
                ["--jinja", "--mmproj", "new.gguf"]
            );
        }
    }
}
