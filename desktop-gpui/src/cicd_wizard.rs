//! CI/CD 原生 4 步配置向导（对齐 `CicdConfigWizard.vue`：项目与分支 / 构建配置 / 部署目标 / 确认创建）。
//! 保存走 core `CoreService::save_cicd_config_exact(Value)`，完整写入 CicdConfig + deploy_modules，
//! 且不做条件清理，保证全部用户字段与模块行真实落库。

use serde_json::{Value, json};

pub const WIZARD_STEPS: [&str; 4] = ["项目与分支", "构建配置", "部署目标", "确认创建"];
pub const BUILD_MODE_OPTIONS: [(&str, &str, &str); 2] = [
    ("local", "本地目录构建", "直接使用本地代码目录扫描并构建"),
    ("git_clone", "独立工作区构建", "由独立 CI 工作区克隆仓库后构建"),
];
pub const BUILD_TOOLS: [(&str, &str); 6] = [
    ("maven", "Maven"), ("npm", "npm"), ("pnpm", "pnpm"),
    ("yarn", "Yarn"), ("gradle", "Gradle"), ("cargo", "Cargo"),
];
pub const ARTIFACT_TYPES: [(&str, &str); 4] = [
    ("auto", "自动"), ("jar", "Jar"), ("jar-plus-lib", "Jar + Lib"), ("dist", "前端 dist"),
];
pub const MODULE_BUILD_TOOLS: [(&str, &str); 6] = [
    ("", "继承全局"), ("maven", "Maven"), ("npm", "npm"),
    ("pnpm", "pnpm"), ("yarn", "Yarn"), ("cargo", "Cargo"),
];

pub fn tool_label(id: &str) -> &str {
    BUILD_TOOLS.iter().find(|(k, _)| *k == id).map(|(_, v)| *v).unwrap_or(id)
}
pub fn artifact_label(id: &str) -> &str {
    ARTIFACT_TYPES.iter().find(|(k, _)| *k == id).map(|(_, v)| *v).unwrap_or(id)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoOption {
    pub id: String,
    pub name: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerOption {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: i64,
    pub group: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvDraft {
    pub name: String,
    pub deploy_path: String,
    pub env_vars: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleDraft {
    pub name: String,
    pub module_path: String,
    pub checked: bool,
    pub remote_subdir: String,
    pub build_path: String,
    pub output_path: String,
    pub build_command: String,
    pub build_tool: String,
    pub artifact_type: String,
    pub artifact_name: String,
    pub lib_filter_rules: String,
    pub expanded: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WizardState {
    pub step: usize,
    pub build_mode: String, // local | git_clone
    pub git_repo_id: String,
    pub name: String,
    pub group_name: String,
    pub deploy_branch: String,
    pub branches: Vec<String>,
    pub local_path: String,
    pub scan_status: String,
    pub scanned_build_tool: String,
    pub scanned_multi: bool,
    pub deploy_mode: String, // mono (parentBuildMode=true) | multi
    pub build_tool: String,
    pub build_command: String,
    pub parent_build_path: String,
    pub output_path: String,
    pub maven_settings: String,
    pub maven_profile: String,
    pub java_home: String,
    pub node_home: String,
    pub maven_home: String,
    pub npm_script: String,
    pub lib_separate: bool,
    pub lib_filter_rules: String,
    pub modules: Vec<ModuleDraft>,
    pub deploy_path: String,
    pub server_ids: Vec<String>,
    pub restart_script: String,
    pub requires_approval: bool,
    pub health_check_url: String,
    pub health_check_timeout: i64,
    pub health_check_retries: i64,
    pub incremental_upload: bool,
    pub environments: Vec<EnvDraft>,
    pub advanced_open: bool,
    pub error: String,
}

impl Default for WizardState {
    fn default() -> Self {
        Self {
            step: 0,
            build_mode: "local".into(),
            git_repo_id: String::new(),
            name: String::new(),
            group_name: "未分组".into(),
            deploy_branch: "main".into(),
            branches: vec!["main".into(), "master".into()],
            local_path: String::new(),
            scan_status: String::new(),
            scanned_build_tool: String::new(),
            scanned_multi: false,
            deploy_mode: "mono".into(),
            build_tool: "maven".into(),
            build_command: String::new(),
            parent_build_path: String::new(),
            output_path: String::new(),
            maven_settings: String::new(),
            maven_profile: String::new(),
            java_home: String::new(),
            node_home: String::new(),
            maven_home: String::new(),
            npm_script: String::new(),
            lib_separate: true,
            lib_filter_rules: String::new(),
            modules: Vec::new(),
            deploy_path: String::new(),
            server_ids: Vec::new(),
            restart_script: String::new(),
            requires_approval: false,
            health_check_url: String::new(),
            health_check_timeout: 30,
            health_check_retries: 2,
            incremental_upload: true,
            environments: Vec::new(),
            advanced_open: false,
            error: String::new(),
        }
    }
}

impl WizardState {
    /// 原版 stepValid：Step1 配置名称必填 + Git 仓库必选；Step3 部署路径必填。
    pub fn step_valid(&self) -> Result<(), String> {
        match self.step {
            0 => {
                if self.name.trim().is_empty() { return Err("请填写配置名称".into()); }
                if self.git_repo_id.trim().is_empty() { return Err("请选择 Git 仓库".into()); }
                Ok(())
            }
            1 => Ok(()),
            2 => {
                if self.deploy_path.trim().is_empty() { return Err("请填写部署路径".into()); }
                if self.server_ids.is_empty() { return Err("请至少选择一台目标服务器".into()); }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub fn next(&mut self) -> bool {
        if let Err(e) = self.step_valid() {
            self.error = e;
            return false;
        }
        self.error.clear();
        if self.step < WIZARD_STEPS.len() - 1 { self.step += 1; true } else { false }
    }
    pub fn prev(&mut self) {
        self.error.clear();
        self.step = self.step.saturating_sub(1);
    }
    pub fn goto(&mut self, step: usize) {
        if step <= self.step && step < WIZARD_STEPS.len() { self.step = step; self.error.clear(); }
    }
    pub fn toggle_server(&mut self, id: String) {
        if self.server_ids.contains(&id) { self.server_ids.retain(|s| s != &id); }
        else { self.server_ids.push(id); }
    }
    pub fn toggle_module(&mut self, name: String) {
        if let Some(m) = self.modules.iter_mut().find(|m| m.name == name) { m.checked = !m.checked; }
    }
    pub fn toggle_module_expand(&mut self, name: String) {
        if let Some(m) = self.modules.iter_mut().find(|m| m.name == name) { m.expanded = !m.expanded; }
    }
    pub fn add_environment(&mut self) {
        self.environments.push(EnvDraft { name: String::new(), deploy_path: String::new(), env_vars: String::new() });
    }
    pub fn remove_environment(&mut self, idx: usize) {
        if idx < self.environments.len() { self.environments.remove(idx); }
    }

    /// 构造 core `save_cicd_config_exact` 接受的完整 JSON（含 deploy_modules 与 servers 对象数组）。
    pub fn to_full_payload(
        &self,
        repos: &[RepoOption],
        servers: &[ServerOption],
        config_id: String,
    ) -> Result<Value, String> {
        for s in 0..3 {
            let mut c = self.clone();
            c.step = s;
            c.step_valid()?;
        }
        let repo = repos.iter().find(|r| r.id == self.git_repo_id);
        let envs: Vec<Value> = self.environments.iter().filter(|e| !e.name.trim().is_empty()).map(|e| {
            let vars: serde_json::Map<String, Value> = e.env_vars.lines()
                .filter_map(|line| line.split_once('='))
                .filter(|(k, _)| !k.trim().is_empty())
                .map(|(k, v)| (k.trim().to_string(), Value::String(v.trim().to_string())))
                .collect();
            json!({
                "name": e.name.trim(),
                "deployPath": if e.deploy_path.trim().is_empty() { self.deploy_path.clone() } else { e.deploy_path.trim().to_string() },
                "servers": self.server_refs(servers),
                "envVars": Value::Object(vars),
            })
        }).collect();
        let server_refs = self.server_refs(servers);
        let modules: Vec<Value> = self.modules.iter().filter(|m| m.checked).map(|m| json!({
            "moduleName": m.name,
            "modulePath": if m.module_path.trim().is_empty() { m.build_path.clone() } else { m.module_path.clone() },
            "buildPath": m.build_path,
            "outputPath": m.output_path,
            "buildCommand": m.build_command,
            "buildTool": if m.build_tool.is_empty() { Value::Null } else { Value::String(m.build_tool.clone()) },
            "artifactType": if m.artifact_type.is_empty() { "auto".into() } else { m.artifact_type.clone() },
            "artifactName": m.artifact_name,
            "libFilterRules": m.lib_filter_rules,
            "deployPath": if m.remote_subdir.trim().is_empty() { Value::Null } else { Value::String(m.remote_subdir.trim().to_string()) },
            "enabled": true,
        })).collect();
        let mut payload = json!({
            "id": config_id,
            "name": self.name.trim(),
            "groupName": self.group_name,
            "gitRepoId": self.git_repo_id,
            "repoUrl": repo.map(|r| Value::String(r.path.clone())).unwrap_or(Value::Null),
            "localPath": if self.local_path.trim().is_empty() { Value::Null } else { Value::String(self.local_path.trim().to_string()) },
            "deployBranch": if self.deploy_branch.trim().is_empty() { "main".into() } else { self.deploy_branch.trim().to_string() },
            "buildTool": self.build_tool,
            "buildCommand": if self.build_command.trim().is_empty() { Value::Null } else { Value::String(self.build_command.trim().to_string()) },
            "buildMode": self.build_mode,
            "parentBuildMode": self.deploy_mode == "mono",
            "parentBuildPath": if self.deploy_mode == "mono" { self.parent_build_path.clone() } else { String::new() },
            "outputPath": if self.output_path.trim().is_empty() { Value::Null } else { Value::String(self.output_path.trim().to_string()) },
            "mavenSettings": if self.maven_settings.trim().is_empty() { Value::Null } else { Value::String(self.maven_settings.trim().to_string()) },
            "mavenProfile": self.maven_profile.clone(),
            "javaHome": if self.java_home.trim().is_empty() { Value::Null } else { Value::String(self.java_home.trim().to_string()) },
            "mavenHome": if self.maven_home.trim().is_empty() { Value::Null } else { Value::String(self.maven_home.trim().to_string()) },
            "npmScript": if self.npm_script.trim().is_empty() { Value::Null } else { Value::String(self.npm_script.trim().to_string()) },
            "nodeHome": if self.node_home.trim().is_empty() { Value::Null } else { Value::String(self.node_home.trim().to_string()) },
            "libSeparate": self.lib_separate,
            "libFilterRules": if self.lib_filter_rules.trim().is_empty() { Value::Null } else { Value::String(self.lib_filter_rules.trim().to_string()) },
            "deployPath": self.deploy_path.trim(),
            "servers": server_refs,
            "healthCheckUrl": if self.health_check_url.trim().is_empty() { Value::Null } else { Value::String(self.health_check_url.trim().to_string()) },
            "healthCheckTimeout": self.health_check_timeout,
            "healthCheckRetries": self.health_check_retries,
            "incrementalUpload": self.incremental_upload,
            "requiresApproval": self.requires_approval,
            "restartScript": self.restart_script.trim(),
            "environments": if envs.is_empty() { Value::Null } else { Value::String(serde_json::to_string(&envs).unwrap_or_default()) },
            "modules": modules,
            "mavenProfile": self.maven_profile.clone(),
            "parentBuildPath": if self.deploy_mode == "mono" { self.parent_build_path.clone() } else { String::new() },
            "createdAt": "",
            "updatedAt": "",
        });
        // serde_json::Map 去重（上述重复 key 由 Map 覆盖，显式重写一次确保语义清晰）
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("mavenProfile".into(), Value::String(self.maven_profile.clone()));
            obj.insert("parentBuildPath".into(), Value::String(if self.deploy_mode == "mono" { self.parent_build_path.clone() } else { String::new() }));
        }
        Ok(payload)
    }

    fn server_refs(&self, servers: &[ServerOption]) -> Value {
        Value::Array(self.server_ids.iter().map(|id| {
            let label = servers.iter().find(|s| s.id == *id).map(|s| s.name.as_str()).unwrap_or("");
            json!({"serverId": id, "label": label, "deployDir": ""})
        }).collect())
    }
}

#[cfg(test)]
mod wizard_tests {
    use super::*;

    #[test]
    fn payload_preserves_repo_id_servers_objects_and_modules() {
        let mut w = WizardState::default();
        w.name = "商城后端".into();
        w.git_repo_id = "repo-mall".into();
        assert!(w.next());
        w.build_tool = "maven".into();
        w.deploy_mode = "mono".into();
        w.parent_build_path = "SRC/mall".into();
        w.output_path = "mall-server/target".into();
        w.lib_separate = true;
        w.lib_filter_rules = "*.jar".into();
        w.modules.push(ModuleDraft {
            name: "seller-api".into(), module_path: "SRC/mall/seller-api".into(), checked: true,
            remote_subdir: "seller-api".into(), build_path: "SRC/mall/seller-api".into(), output_path: "target".into(),
            build_command: "mvn -pl seller-api package".into(), build_tool: "maven".into(),
            artifact_type: "jar-plus-lib".into(), artifact_name: "seller-api.jar".into(),
            lib_filter_rules: "*.jar".into(), expanded: false,
        });
        assert!(w.next(), "Step2 无条件通过");
        w.deploy_path = "/opt/mall".into();
        assert!(!w.next(), "未选服务器不可前进");
        w.toggle_server("srv-1".into());
        assert!(w.next());
        w.health_check_url = "http://127.0.0.1/health".into();
        w.restart_script = "systemctl restart mall".into();
        w.add_environment();
        w.environments[0].name = "prod".into();
        w.environments[0].env_vars = "SPRING_PROFILES_ACTIVE=prod".into();
        let repos = vec![RepoOption { id: "repo-mall".into(), name: "商城后端".into(), path: "/tmp/mall".into() }];
        let servers = vec![ServerOption { id: "srv-1".into(), name: "支付网关-01".into(), host: "203.0.113.11".into(), port: 22, group: "生产".into() }];
        let p = w.to_full_payload(&repos, &servers, "cicd_test".into()).unwrap();
        assert_eq!(p["buildMode"], "local");
        assert_eq!(p["parentBuildMode"], true);
        assert_eq!(p["parentBuildPath"], "SRC/mall");
        assert_eq!(p["gitRepoId"], "repo-mall");
        assert_eq!(p["servers"], json!([{"serverId":"srv-1","label":"支付网关-01","deployDir":""}]));
        let mods = p["modules"].as_array().unwrap();
        assert_eq!(mods.len(), 1);
        assert_eq!(mods[0]["modulePath"], "SRC/mall/seller-api");
        assert_eq!(mods[0]["deployPath"], "seller-api");
        assert_eq!(mods[0]["artifactName"], "seller-api.jar");
        assert_eq!(mods[0]["enabled"], true);
        assert!(p["environments"].as_str().unwrap().contains("SPRING_PROFILES_ACTIVE"));
    }
}
