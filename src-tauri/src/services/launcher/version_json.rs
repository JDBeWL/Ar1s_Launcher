//! 版本 JSON 加载和合并逻辑
//!
//! 沿 inheritsFrom 逐级合并父版本，libraries 与 arguments 去重、子版本优先

use crate::errors::LauncherError;
use crate::utils::file_utils;
use std::collections::HashSet;
use std::fs;
use std::path::Path;

/// 加载版本 JSON 并沿 inheritsFrom 合并父版本，子级字段优先
pub fn load_and_merge_version_json(
    game_dir: &Path,
    version: &str,
) -> Result<serde_json::Value, LauncherError> {
    load_for_java(game_dir, version, super::java::JavaArch::Unknown)
}

/// 在子库覆盖父库之前处理当前 JVM 位数，避免被禁用的子库遮住可用的父库。
pub(crate) fn load_for_java(
    game_dir: &Path,
    version: &str,
    arch: super::java::JavaArch,
) -> Result<serde_json::Value, LauncherError> {
    file_utils::validate_version_id_or_error(version)?;
    let version_dir = file_utils::version_dir(&game_dir.join("versions"), version)?;
    let version_json_path = version_dir.join(format!("{}.json", version));

    if !version_json_path.exists() {
        return Err(LauncherError::Custom(format!(
            "版本 {} 的json文件不存在!",
            version
        )));
    }

    let version_json_str = fs::read_to_string(&version_json_path)?;
    let mut version_json: serde_json::Value = serde_json::from_str(&version_json_str)?;
    super::adapt_java_arch(&mut version_json, arch);

    if let Some(mut parent_id) = version_json
        .get("inheritsFrom")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
    {
        let versions_base = game_dir.join("versions");
        let mut visited = HashSet::new();
        visited.insert(version.to_string());
        let mut shared = crate::utils::minecraft::shared_core(&version_json).is_some();
        while !parent_id.is_empty() {
            if shared {
                let mut core = crate::utils::minecraft::read_core(game_dir, &parent_id)?;
                super::adapt_java_arch(&mut core, arch);
                merge_parent(&mut version_json, &parent_id, &core);
                break;
            }
            if !visited.insert(parent_id.clone()) {
                return Err(LauncherError::Custom(format!(
                    "版本继承链存在循环，{} 重复出现",
                    parent_id
                )));
            }
            file_utils::validate_version_id_or_error(&parent_id)?;
            let parent_json_path = file_utils::version_dir(&versions_base, &parent_id)?
                .join(format!("{}.json", parent_id));
            if !parent_json_path.exists() {
                break;
            }
            let parent_str = fs::read_to_string(&parent_json_path)?;
            let mut parent_json: serde_json::Value = serde_json::from_str(&parent_str)?;
            super::adapt_java_arch(&mut parent_json, arch);

            shared = crate::utils::minecraft::shared_core(&parent_json).is_some();
            merge_parent(&mut version_json, &parent_id, &parent_json);

            if let Some(next_parent) = parent_json.get("inheritsFrom").and_then(|v| v.as_str()) {
                parent_id = next_parent.to_string();
            } else {
                break;
            }
        }
    }
    Ok(version_json)
}

pub(crate) fn merge_parent(
    child: &mut serde_json::Value,
    parent_id: &str,
    parent: &serde_json::Value,
) {
    // 外部实例可以继承新实例。合并后的内存配置仍需让 classpath 指向同一个共享核心。
    if let Some(mc) = crate::utils::minecraft::shared_core(parent)
        && child["jar"].is_null()
    {
        child["inheritsFrom"] = serde_json::json!(mc);
    }
    if parent["inheritsFrom"].is_null() && parent["jar"].is_null() && child["jar"].is_null() {
        child["jar"] = serde_json::json!(parent_id);
    }
    merge_libraries(child, parent);
    merge_arguments(child, parent);
    merge_other_fields(child, parent);
}

fn library_key(name: &str) -> String {
    let mut parts = name.split(':');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(group), Some(artifact), Some(version))
            if matches!(
                group,
                "org.ow2.asm" | "net.fabricmc" | "org.quiltmc" | "org.spongepowered"
            ) =>
        {
            format!(
                "{}:{}:{}:{}",
                group,
                artifact,
                parts.collect::<Vec<_>>().join(":"),
                version.split_once('@').map_or("jar", |(_, ext)| ext)
            )
        }
        _ => name.to_string(),
    }
}
fn merge_libraries(version_json: &mut serde_json::Value, parent_json: &serde_json::Value) {
    let Some(parent_libs) = parent_json.get("libraries").and_then(|v| v.as_array()) else {
        return;
    };

    let mut merged_libs: Vec<serde_json::Value> = Vec::new();
    let mut seen = HashSet::new();

    if let Some(cur_libs) = version_json.get("libraries").and_then(|v| v.as_array()) {
        for lib in cur_libs {
            if let Some(name) = lib.get("name").and_then(|n| n.as_str())
                && crate::utils::minecraft::evaluate_rules(lib.get("rules"))
            {
                seen.insert(library_key(name));
            }
            merged_libs.push(lib.clone());
        }
    }

    for lib in parent_libs {
        if let Some(name) = lib.get("name").and_then(|n| n.as_str())
            && seen.contains(&library_key(name))
        {
            continue;
        }
        merged_libs.push(lib.clone());
    }

    if !merged_libs.is_empty() {
        version_json["libraries"] = serde_json::Value::Array(merged_libs);
    }
}

pub(super) fn legacy_tokens(raw: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut token = String::new();
    let mut quoted = false;
    for c in raw.chars() {
        if c == '"' {
            quoted = !quoted;
        } else if !quoted && c.is_whitespace() {
            if !token.is_empty() {
                result.push(std::mem::take(&mut token));
            }
        } else {
            token.push(c);
        }
    }
    if !token.is_empty() {
        result.push(token);
    }
    result
}
pub(crate) fn merge_arguments(
    version_json: &mut serde_json::Value,
    parent_json: &serde_json::Value,
) {
    if version_json.get("arguments").is_none()
        && let Some(raw) = version_json["minecraftArguments"].as_str()
    {
        version_json["arguments"] = serde_json::json!({"game":legacy_tokens(raw)});
    }
    if let Some(parent_args) = parent_json.get("arguments") {
        if version_json.get("arguments").is_none() {
            version_json["arguments"] = parent_args.clone();
            return;
        }

        if let Some(parent_game_arr) = parent_args.get("game").and_then(|g| g.as_array()).cloned() {
            merge_game_arguments(version_json, parent_game_arr);
        }

        if let Some(parent_jvm_arr) = parent_args.get("jvm").and_then(|j| j.as_array()).cloned() {
            merge_jvm_arguments(version_json, parent_jvm_arr);
        }
    } else if let Some(parent_mc_args) = parent_json.get("minecraftArguments")
        && let Some(mc_args_str) = parent_mc_args.as_str()
    {
        let parts: Vec<serde_json::Value> = legacy_tokens(mc_args_str)
            .into_iter()
            .map(serde_json::Value::String)
            .collect();

        if version_json.get("arguments").is_none() {
            let mut args_obj = serde_json::Map::new();
            args_obj.insert("game".to_string(), serde_json::Value::Array(parts));
            version_json["arguments"] = serde_json::Value::Object(args_obj);
        } else {
            merge_game_arguments(version_json, parts);
        }
    }
}

fn merge_game_arguments(
    version_json: &mut serde_json::Value,
    parent_game_arr: Vec<serde_json::Value>,
) {
    if version_json
        .get("arguments")
        .and_then(|a| a.get("game"))
        .is_none()
    {
        version_json["arguments"]["game"] = serde_json::Value::Array(parent_game_arr);
        return;
    }

    if let Some(child_game_arr) = version_json
        .get("arguments")
        .and_then(|a| a.get("game"))
        .and_then(|g| g.as_array())
        .cloned()
    {
        version_json["arguments"]["game"] =
            serde_json::Value::Array(merge_arg_groups(&parent_game_arr, &child_game_arr));
    }
}

/// 合并 jvm 数组；新版 Forge 1.13+ 需从父版本继承 --module-path 等参数
fn merge_jvm_arguments(
    version_json: &mut serde_json::Value,
    parent_jvm_arr: Vec<serde_json::Value>,
) {
    if version_json
        .get("arguments")
        .and_then(|a| a.get("jvm"))
        .is_none()
    {
        version_json["arguments"]["jvm"] = serde_json::Value::Array(parent_jvm_arr);
        return;
    }

    if let Some(child_jvm_arr) = version_json
        .get("arguments")
        .and_then(|a| a.get("jvm"))
        .and_then(|j| j.as_array())
        .cloned()
    {
        // 子版本的 JVM 参数优先，父版本的参数追加到前面
        version_json["arguments"]["jvm"] =
            serde_json::Value::Array(merge_arg_groups(&parent_jvm_arr, &child_jvm_arr));
    }
}

/// 把参数数组切成「不可拆的组」：`--add-opens` 这类开关和它后面的值是一体的
fn group_arguments(items: &[serde_json::Value]) -> Vec<Vec<serde_json::Value>> {
    let mut groups: Vec<Vec<serde_json::Value>> = Vec::new();
    let mut index = 0;

    while index < items.len() {
        let item = &items[index];

        if let Some(token) = item.as_str() {
            // 形如 `-cp` / `--add-opens` 的纯开关，与紧随其后的值合成一组；
            // 带 `=` 的（`--enable-native-access=ALL-UNNAMED`）本身就是完整参数
            let is_pair = token.starts_with('-')
                && !token.contains('=')
                && items
                    .get(index + 1)
                    .and_then(|next| next.as_str())
                    .is_some_and(|next| !next.starts_with('-'));

            if is_pair {
                groups.push(vec![item.clone(), items[index + 1].clone()]);
                index += 2;
                continue;
            }
        }

        groups.push(vec![item.clone()]);
        index += 1;
    }

    groups
}

/// 按「组」去重合并：按单个 token 去重会把父版本的 `--add-exports` 开关删掉、只剩裸值，
/// JVM 于是把裸值当主类，直接 ClassNotFoundException 退出（NeoForge 26.x 秒退就是这个）
fn merge_arg_groups(
    parent: &[serde_json::Value],
    child: &[serde_json::Value],
) -> Vec<serde_json::Value> {
    let child_groups = group_arguments(child);
    let mut merged: Vec<serde_json::Value> = Vec::new();

    for group in group_arguments(parent) {
        let overridden = group.first().and_then(|v| v.as_str()).is_some_and(|flag| {
            (matches!(
                flag,
                "--width"
                    | "--height"
                    | "--version"
                    | "--gameDir"
                    | "--assetsDir"
                    | "--assetIndex"
                    | "--launchTarget"
                    | "-cp"
                    | "-classpath"
                    | "--module-path"
                    | "-p"
            ) || flag.starts_with("--fml."))
                && child_groups.iter().any(|g| g.first() == group.first())
                || (flag.starts_with("-D")
                    && flag.split_once('=').is_some_and(|(key, _)| {
                        child_groups.iter().any(|g| {
                            g[0].as_str()
                                .and_then(|s| s.split_once('='))
                                .is_some_and(|(k, _)| k == key)
                        })
                    }))
        });
        if !overridden && !child_groups.contains(&group) {
            merged.extend(group);
        }
    }
    merged.extend(child.iter().cloned());
    merged
}

/// 合并其他顶层字段（不覆盖已有）
fn merge_other_fields(version_json: &mut serde_json::Value, parent_json: &serde_json::Value) {
    if let Some(obj) = parent_json.as_object() {
        for (k, v) in obj.iter() {
            if version_json.get(k).is_none() {
                version_json[k] = v.clone();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{group_arguments, load_and_merge_version_json, merge_arg_groups};
    use serde_json::{Value, json};

    fn strings(items: &[&str]) -> Vec<Value> {
        items.iter().map(|s| json!(s)).collect()
    }

    #[test]
    fn legacy_paths_keep_spaces_and_child_overrides_singletons() {
        assert_eq!(
            super::legacy_tokens(r#"--gameDir "D:\My Games\MC" --demo"#),
            ["--gameDir", r"D:\My Games\MC", "--demo"]
        );
        let parent = strings(&["--launchTarget", "old", "--tweakClass", "A", "-Dkey=old"]);
        let child = strings(&["--launchTarget", "new", "--tweakClass", "B", "-Dkey=new"]);
        assert_eq!(
            merge_arg_groups(&parent, &child),
            strings(&[
                "--tweakClass",
                "A",
                "--launchTarget",
                "new",
                "--tweakClass",
                "B",
                "-Dkey=new"
            ])
        );
    }
    #[test]
    fn inherited_main_class_is_used_unless_the_loader_overrides_it() {
        let dir = tempfile::TempDir::new().unwrap();
        let versions = dir.path().join("versions");
        for (id, config) in [
            (
                "26.4",
                json!({"id":"26.4", "mainClass":"net.minecraft.client.main.Main"}),
            ),
            (
                "Vanilla Pack",
                json!({"id":"Vanilla Pack", "inheritsFrom":"26.4"}),
            ),
            (
                "Fabric Pack",
                json!({"id":"Fabric Pack", "inheritsFrom":"26.4",
                "mainClass":"net.fabricmc.loader.impl.launch.knot.KnotClient"}),
            ),
        ] {
            let path = versions.join(id);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join(format!("{id}.json")), config.to_string()).unwrap();
        }
        let vanilla = load_and_merge_version_json(dir.path(), "Vanilla Pack").unwrap();
        assert_eq!(vanilla["mainClass"], "net.minecraft.client.main.Main");
        let fabric = load_and_merge_version_json(dir.path(), "Fabric Pack").unwrap();
        assert_eq!(
            fabric["mainClass"],
            "net.fabricmc.loader.impl.launch.knot.KnotClient"
        );
    }

    #[test]
    fn test_inherits_cycle_is_rejected() {
        let dir = tempfile::TempDir::new().unwrap();
        let versions = dir.path().join("versions");
        for (id, parent) in [("cycle-a", "cycle-b"), ("cycle-b", "cycle-a")] {
            let version_dir = versions.join(id);
            std::fs::create_dir_all(&version_dir).unwrap();
            std::fs::write(
                version_dir.join(format!("{id}.json")),
                format!(r#"{{"id":"{id}","inheritsFrom":"{parent}"}}"#),
            )
            .unwrap();
        }

        let err = load_and_merge_version_json(dir.path(), "cycle-a").unwrap_err();

        assert!(err.to_string().contains("循环"), "{err}");
    }

    /// 1.21+/26.x 的原版与 NeoForge 都写了 `--add-exports`，按 token 去重会留下没有开关的裸值
    #[test]
    fn test_repeated_flags_keep_their_own_values() {
        let parent = strings(&[
            "--enable-native-access=ALL-UNNAMED",
            "--add-exports",
            "java.base/jdk.internal.misc=ALL-UNNAMED",
            "-cp",
            "${classpath}",
        ]);
        let child = strings(&[
            "--add-opens",
            "java.base/java.lang.invoke=ALL-UNNAMED",
            "--add-exports",
            "jdk.naming.dns/com.sun.jndi.dns=java.naming",
        ]);

        let merged = merge_arg_groups(&parent, &child);

        assert_eq!(
            merged,
            strings(&[
                "--enable-native-access=ALL-UNNAMED",
                "--add-exports",
                "java.base/jdk.internal.misc=ALL-UNNAMED",
                "-cp",
                "${classpath}",
                "--add-opens",
                "java.base/java.lang.invoke=ALL-UNNAMED",
                "--add-exports",
                "jdk.naming.dns/com.sun.jndi.dns=java.naming",
            ])
        );
    }

    /// 任何以 `-` 开头的开关后面紧跟的值都必须成组，否则合并后会出现裸值
    #[test]
    fn test_no_option_is_left_without_its_value() {
        let parent = strings(&["--add-opens", "java.base/java.lang=ALL-UNNAMED"]);
        let child = strings(&["--add-opens", "java.base/java.util=ALL-UNNAMED"]);

        let merged = merge_arg_groups(&parent, &child);

        let mut index = 0;
        while index < merged.len() {
            let token = merged[index].as_str().unwrap();
            if token.starts_with('-') && !token.contains('=') {
                assert!(
                    merged
                        .get(index + 1)
                        .is_some_and(|v| !v.as_str().unwrap_or("").starts_with('-')),
                    "{} 后面没有值: {:?}",
                    token,
                    merged
                );
                index += 2;
            } else {
                assert!(
                    token.starts_with('-') || token == "${classpath}",
                    "出现了不该有的裸参数: {} ({:?})",
                    token,
                    merged
                );
                index += 1;
            }
        }
    }

    /// 完全相同的组才去重，父子版本都写了同一条时只留一份
    #[test]
    fn test_identical_groups_are_deduped() {
        let parent = strings(&["-Dfoo=bar", "--add-opens", "a/b=ALL-UNNAMED"]);
        let child = strings(&["--add-opens", "a/b=ALL-UNNAMED"]);

        let merged = merge_arg_groups(&parent, &child);

        assert_eq!(
            merged,
            strings(&["-Dfoo=bar", "--add-opens", "a/b=ALL-UNNAMED"])
        );
    }

    #[test]
    fn test_rules_objects_stay_whole() {
        let parent = vec![json!({
            "rules": [{ "action": "allow", "os": { "name": "windows" } }],
            "value": "-XX:+Foo"
        })];
        let child = strings(&["-Xss1M"]);

        let merged = merge_arg_groups(&parent, &child);

        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0], parent[0]);
    }

    /// 分组时带 `=` 的参数本身就是完整的，不该吃掉后面的值
    #[test]
    fn test_equals_form_is_not_paired() {
        let groups = group_arguments(&strings(&["--add-opens=a/b", "--username", "Steve"]));

        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0], strings(&["--add-opens=a/b"]));
        assert_eq!(groups[1], strings(&["--username", "Steve"]));
    }

    #[test]
    fn launch_audit_library_override() {
        let dir = tempfile::tempdir().unwrap();
        for (id, json) in [
            (
                "Base",
                json!({"id":"Base","mainClass":"Main","libraries":[{"name":"test:lib:1","downloads":{"artifact":{"path":"lib1.jar"}}}]}),
            ),
            (
                "Sky",
                json!({"id":"Sky","inheritsFrom":"Base","libraries":[{"name":"test:lib:1","downloads":{"artifact":{"path":"custom.jar"}}}]}),
            ),
        ] {
            let d = dir.path().join("versions").join(id);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join(format!("{id}.json")), json.to_string()).unwrap();
        }
        std::fs::create_dir(dir.path().join("libraries")).unwrap();
        std::fs::write(
            dir.path().join("versions/Base/Base.jar"),
            crate::utils::file_utils::test_jar_bytes(),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("libraries/custom.jar"),
            crate::utils::file_utils::test_jar_bytes(),
        )
        .unwrap();
        let m = load_and_merge_version_json(dir.path(), "Sky").unwrap();
        let cp = crate::services::launcher::classpath::build_classpath(
            &m,
            &dir.path().join("libraries"),
            &dir.path().join("versions/Sky"),
            &|_, _| {},
        )
        .unwrap();
        let missing =
            crate::services::file_verification::validate_files(dir.path(), "Sky").unwrap();
        println!("classpath={cp:?} incomplete={missing:?}");
        assert!(missing.is_empty());
    }
}

#[test]
fn shared_client_is_used_for_launch_java_and_repair_even_when_a_legacy_base_exists() {
    use crate::services::{
        file_verification,
        launcher::{classpath, java_requirement},
    };
    use serde_json::json;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let client = file_utils::test_jar_bytes();
    let base = json!({"id":"1.20.1","mainClass":"Main","javaVersion":{"majorVersion":17},
        "downloads":{"client":{"url":"https://example.invalid/client.jar","sha1":file_utils::sha1_hex(&client)}}});
    for (dir, id, profile) in [
        (".ar1s/cores", "1.20.1", base),
        (
            "versions",
            "1.20.1",
            json!({"id":"1.20.1","mainClass":"Custom","javaVersion":{"majorVersion":21}}),
        ),
        (
            "versions",
            "Old",
            json!({"id":"Old","inheritsFrom":"1.20.1"}),
        ),
        (
            "versions",
            "Nested",
            json!({"id":"Nested","inheritsFrom":"New"}),
        ),
        (
            "versions",
            "New",
            json!({"id":"New","inheritsFrom":"1.20.1","jar":"1.20.1","ar1sSharedCore":"1.20.1"}),
        ),
    ] {
        let folder = root.join(dir).join(id);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(format!("{id}.json")), profile.to_string()).unwrap();
    }
    for (name, storage, java, main) in [
        ("Old", "versions", 21, "Custom"),
        ("New", ".ar1s/cores", 17, "Main"),
        ("Nested", ".ar1s/cores", 17, "Main"),
    ] {
        let jar = root.join(storage).join("1.20.1/1.20.1.jar");
        fs::write(&jar, &client).unwrap();
        let profile = load_and_merge_version_json(root, name).unwrap();
        assert_eq!(profile["mainClass"], main);
        let path = classpath::build_classpath(
            &profile,
            &root.join("libraries"),
            &root.join("versions").join(name),
            &|_, _| {},
        )
        .unwrap();
        assert_eq!(path, vec![jar]);
        assert_eq!(
            java_requirement::analyze(name, root).declared_java,
            Some(java)
        );
        assert!(
            file_verification::validate_files(root, name)
                .unwrap()
                .is_empty()
        );
    }
    fs::remove_file(root.join(".ar1s/cores/1.20.1/1.20.1.jar")).unwrap();
    assert!(
        !file_verification::validate_files(root, "New")
            .unwrap()
            .is_empty()
    );
    assert!(
        file_verification::validate_files(root, "Old")
            .unwrap()
            .is_empty()
    );
}
