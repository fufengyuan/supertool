//! 数据库连接表单解析与 CRUD 校验（纯逻辑，可单测）。

use serde_json::{Value, json};
use supertool_core::db_pool::DbConnectionConfig;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DbForm {
    pub id: String,
    pub name: String,
    pub db_type: String,
    pub host: String,
    pub port: String,
    pub username: String,
    pub password: String,
    pub db_name: String,
    pub db_index: String,
    pub path: String,
    pub requires_approval: bool,
}

impl DbForm {
    /// 连接目标校验（对齐原版 ConnectionForm：名称非空 + SQLite 需路径 / 其它类型需主机）。
    fn validate_target(&self) -> Result<(), String> {
        match self.db_type.as_str() {
            "sqlite" => {
                if self.path.trim().is_empty() {
                    return Err("SQLite 需要数据库文件路径".into());
                }
            }
            "mysql" | "postgres" | "postgresql" | "redis" | "elasticsearch" => {
                if self.host.trim().is_empty() {
                    return Err("主机地址不能为空".into());
                }
            }
            other => return Err(format!("不支持的数据库类型: {}", other)),
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("连接名称不能为空".into());
        }
        self.validate_target()
    }

    fn build_config(&self) -> DbConnectionConfig {
        let port = self.port.trim().parse::<i64>().unwrap_or_else(|_| {
            match self.db_type.as_str() {
                "mysql" => 3306,
                "postgres" | "postgresql" => 5432,
                "redis" => 6379,
                "elasticsearch" => 9200,
                _ => 0,
            }
        });
        DbConnectionConfig {
            id: if self.id.is_empty() { uuid::Uuid::new_v4().to_string() } else { self.id.clone() },
            name: self.name.trim().into(),
            db_type: self.db_type.clone(),
            host: self.host.trim().into(),
            port,
            username: self.username.trim().into(),
            // 空密码表示保留库中旧密码（编辑）或无密码（SQLite）
            password: if self.password.is_empty() { None } else { Some(self.password.clone()) },
            db_name: if self.db_name.trim().is_empty() { None } else { Some(self.db_name.trim().into()) },
            db_index: self.db_index.trim().parse::<i64>().ok(),
            path: if self.path.trim().is_empty() { None } else { Some(self.path.trim().into()) },
        }
    }

    pub fn to_config(&self) -> Result<DbConnectionConfig, String> {
        self.validate()?;
        Ok(self.build_config())
    }

    /// 弹窗「测试连接」不要求填写连接名称（与原版 handleTestConnection 一致），
    /// 但仍校验目标字段（SQLite 路径 / 其它类型主机）。
    pub fn to_config_for_test(&self) -> Result<DbConnectionConfig, String> {
        self.validate_target()?;
        Ok(self.build_config())
    }
}

#[allow(dead_code)]
pub fn parse_db_connections(value: &Value) -> Result<Vec<DbConnectionConfig>, String> {
    let arr = value.as_array().ok_or("db_connections 返回值不是数组")?;
    arr.iter()
        .map(|v| {
            Ok(DbConnectionConfig {
                id: v.get("id").and_then(Value::as_str).unwrap_or_default().into(),
                name: v.get("name").and_then(Value::as_str).unwrap_or_default().into(),
                db_type: v.get("type").and_then(Value::as_str).unwrap_or("sqlite").into(),
                host: v.get("host").and_then(Value::as_str).unwrap_or_default().into(),
                port: v.get("port").and_then(Value::as_i64).unwrap_or(0),
                username: v.get("username").and_then(Value::as_str).unwrap_or_default().into(),
                password: v.get("password").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string),
                db_name: v.get("dbName").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string),
                db_index: v.get("dbIndex").and_then(Value::as_i64),
                path: v.get("path").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string),
            })
        })
        .collect()
}

#[allow(dead_code)]
pub fn form_from_config(c: &DbConnectionConfig) -> DbForm {
    DbForm {
        id: c.id.clone(),
        name: c.name.clone(),
        db_type: c.db_type.clone(),
        host: c.host.clone(),
        port: c.port.to_string(),
        username: c.username.clone(),
        password: String::new(), // 凭据不回显
        db_name: c.db_name.clone().unwrap_or_default(),
        db_index: c.db_index.map(|v| v.to_string()).unwrap_or_default(),
        path: c.path.clone().unwrap_or_default(),
        requires_approval: false,
    }
}

/// SQLite 索引信息解析（PRAGMA index_list + index_info 的合并结果）
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub struct IndexInfo {
    pub name: String,
    pub columns: Vec<String>,
    pub unique: bool,
}

/// PRAGMA index_info("idx") 返回的列名集合
#[allow(dead_code)]
pub fn parse_sqlite_index_columns(index_info: &Value) -> Vec<String> {
    index_info
        .get("rows")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|r| r.get("name").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// PRAGMA index_list("table") 的索引名与唯一标记
pub fn parse_sqlite_index_list(index_list: &Value) -> Vec<(String, bool)> {
    index_list
        .get("rows")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|r| {
                    Some((
                        r.get("name")?.as_str()?.to_string(),
                        r.get("unique").and_then(Value::as_i64).unwrap_or(0) != 0,
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn form_validation_and_config() {
        let mut f = DbForm {
            name: "local".into(), db_type: "sqlite".into(),
            path: "/tmp/test.db".into(), ..Default::default()
        };
        assert!(f.validate().is_ok());
        let c = f.to_config().unwrap();
        assert_eq!(c.db_type, "sqlite");
        assert_eq!(c.path.as_deref(), Some("/tmp/test.db"));
        f.path.clear();
        assert!(f.validate().unwrap_err().contains("文件路径"));
        assert!(f.to_config_for_test().is_err(), "测试连接也必须有路径");
        assert!(DbForm { db_type: "sqlite".into(), ..Default::default() }.to_config_for_test().is_err());

        f.db_type = "mysql".into();
        f.name.clear();
        f.host = "127.0.0.1".into();
        assert!(f.validate().unwrap_err().contains("连接名称"));
        assert!(f.to_config_for_test().is_ok(), "测试连接允许名称留空");
        // 对齐原版：用户名不必填（保存按钮只校验名称 + 主机/路径）
        f.name = "net".into();
        f.username.clear();
        assert_eq!(f.to_config().unwrap().port, 3306);

        f.db_type = "postgresql".into();
        f.host.clear();
        assert!(f.validate().unwrap_err().contains("主机地址"));
        f.host = "127.0.0.1".into();
        assert_eq!(f.to_config().unwrap().port, 5432);

        f.db_type = "redis".into();
        f.db_index = "3".into();
        let rc = f.to_config().unwrap();
        assert_eq!(rc.port, 6379);
        assert_eq!(rc.db_index, Some(3));

        f.db_type = "elasticsearch".into();
        f.db_index.clear();
        assert_eq!(f.to_config().unwrap().port, 9200);

        f.db_type = "oracle".into();
        assert!(f.validate().unwrap_err().contains("不支持的数据库类型"));
    }

    #[test]
    fn parse_connections_and_form_roundtrip() {
        let v = json!([{"id":"c1","name":"lite","type":"sqlite","path":"/tmp/t.db","host":"","port":0,"username":"","password":""}]);
        let list = parse_db_connections(&v).unwrap();
        assert_eq!(list.len(), 1);
        let form = form_from_config(&list[0]);
        assert_eq!(form.path, "/tmp/t.db");
        assert!(form.password.is_empty(), "密码不回显");
    }

    #[test]
    fn parse_sqlite_index_pragmas() {
        let list = json!({"rows":[{"name":"idx_big_name","unique":0},{"name":"sqlite_autoindex_1","unique":1}]});
        let infos = json!({"rows":[{"seqno":0,"cid":1,"name":"name"}]});
        assert_eq!(parse_sqlite_index_list(&list), vec![("idx_big_name".into(), false), ("sqlite_autoindex_1".into(), true)]);
        assert_eq!(parse_sqlite_index_columns(&infos), vec!["name"]);
    }
}

pub fn pick_first_sqlite_path(paths: Option<Vec<std::path::PathBuf>>) -> Option<String> {
    let p = paths?.into_iter().next()?;
    let s = p.to_string_lossy().trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

#[cfg(test)]
mod picker_tests {
    use super::*;

    #[test]
    fn native_picker_first_path_backfill_logic() {
        assert_eq!(pick_first_sqlite_path(None), None);
        assert_eq!(pick_first_sqlite_path(Some(vec![])), None);
        let p = vec![std::path::PathBuf::from("/tmp/a.sqlite"), std::path::PathBuf::from("/tmp/b.sqlite")];
        assert_eq!(pick_first_sqlite_path(Some(p)), Some("/tmp/a.sqlite".into()));
    }
}
