use crate::db::{ApiResponse, Database, Project, ProjectStats};
use rusqlite::params;

pub fn row_to_project(row: &rusqlite::Row<'_>) -> rusqlite::Result<Project> {
    let archived: i64 = row.get("archived")?;
    Ok(Project {
        id: row.get("id")?,
        name: row.get("name")?,
        description: row.get("description")?,
        color: row.get("color")?,
        repo_path: row.get("repoPath").ok(),
        branch: row.get("branch").ok(),
        repo_path2: row.get("repoPath2").ok(),
        branch2: row.get("branch2").ok(),
        git_url1: row.get("gitUrl1").ok(),
        git_url2: row.get("gitUrl2").ok(),
        git_repo_id: row.get("gitRepoId").ok(),
        git_repo_id2: row.get("gitRepoId2").ok(),
        category: row.get("category").ok(),
        created_at: row.get("createdAt")?,
        updated_at: row.get("updatedAt")?,
        archived: archived == 1,
    })
}

pub fn get_projects(db: &mut Database, only_active: bool) -> ApiResponse<Vec<Project>> {
    let mut query = "SELECT * FROM projects".to_string();
    if only_active {
        query.push_str(" WHERE archived = 0");
    }
    query.push_str(" ORDER BY createdAt DESC");

    match db.conn().prepare(&query) {
        Ok(mut stmt) => match stmt.query_map([], row_to_project) {
            Ok(rows) => {
                let projects: Result<Vec<Project>, rusqlite::Error> = rows.collect();
                match projects {
                    Ok(list) => ApiResponse::ok(list),
                    Err(e) => ApiResponse::err(format!("Query failed: {}", e)),
                }
            }
            Err(e) => ApiResponse::err(format!("Query failed: {}", e)),
        },
        Err(e) => ApiResponse::err(format!("Prepare failed: {}", e)),
    }
}

pub fn add_project(db: &mut Database, project: Project) -> ApiResponse<Project> {
    // 主键兜底（CLAUDE.md 第 4 条）：传空才生成，非空沿用调用方给的。
    //
    // 原先**必须**由调用方提供 id —— `CoreService::add_project` 走
    // `serde_json::from_value::<Project>` 严格反序列化，缺 id 直接报
    // `missing field 'id'`（2026-10-14 实测）。GUI 由前端
    // `crypto.randomUUID()` 掩盖了这一点，CLI / Web / 未来调用方会踩到。
    // 与 `add_nginx_preset` 同一范式。
    let mut project = project;
    if project.id.trim().is_empty() {
        project.id = format!("proj_{}", uuid::Uuid::new_v4().simple());
    }
    let project = project;
    let result = db.conn_mut().execute(
        "INSERT INTO projects (id, name, description, color, repoPath, branch, repoPath2, branch2, gitUrl1, gitUrl2, gitRepoId, gitRepoId2, category, createdAt, updatedAt, archived)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        params![
            project.id,
            project.name,
            project.description,
            project.color,
            project.repo_path,
            project.branch,
            project.repo_path2,
            project.branch2,
            project.git_url1,
            project.git_url2,
            project.git_repo_id,
            project.git_repo_id2,
            project.category,
            project.created_at,
            project.updated_at,
            if project.archived { 1 } else { 0 }
        ],
    );
    match result {
        Ok(_) => ApiResponse::ok(project),
        Err(e) => ApiResponse::err(format!("Insert failed: {}", e)),
    }
}

pub fn update_project(db: &mut Database, project: Project) -> ApiResponse<Project> {
    let result = db.conn_mut().execute(
        "UPDATE projects SET name=?2, description=?3, color=?4, repoPath=?5, branch=?6, repoPath2=?7, branch2=?8, gitUrl1=?9, gitUrl2=?10, gitRepoId=?11, gitRepoId2=?12, category=?13, updatedAt=?14, archived=?15 WHERE id=?1",
        params![
            project.id,
            project.name,
            project.description,
            project.color,
            project.repo_path,
            project.branch,
            project.repo_path2,
            project.branch2,
            project.git_url1,
            project.git_url2,
            project.git_repo_id,
            project.git_repo_id2,
            project.category,
            project.updated_at,
            if project.archived { 1 } else { 0 }
        ],
    );
    match result {
        Ok(0) => ApiResponse::err(format!("Project not found: {}", project.id)),
        Ok(_) => ApiResponse::ok(project),
        Err(e) => ApiResponse::err(format!("Update failed: {}", e)),
    }
}

pub fn delete_project(db: &mut Database, id: String) -> ApiResponse<String> {
    // 级联删除关联的 todo
    if let Err(e) = db
        .conn_mut()
        .execute("DELETE FROM todos WHERE projectId = ?1", params![id])
    {
        return ApiResponse::err(format!("Delete todos failed: {}", e));
    }
    let result = db
        .conn_mut()
        .execute("DELETE FROM projects WHERE id = ?1", params![id]);
    match result {
        Ok(0) => ApiResponse::err(format!("Project not found: {}", id)),
        Ok(_) => ApiResponse::ok(id),
        Err(e) => ApiResponse::err(format!("Delete failed: {}", e)),
    }
}

pub fn get_project_stats(db: &mut Database, project_id: String) -> ApiResponse<ProjectStats> {
    let mut stmt = match db.conn().prepare(
        "SELECT COUNT(*) as total, SUM(CASE WHEN completed = 1 THEN 1 ELSE 0 END) as completed FROM todos WHERE projectId = ?1"
    ) {
        Ok(s) => s,
        Err(e) => return ApiResponse::err(format!("Prepare failed: {}", e)),
    };

    match stmt.query_row(params![project_id], |row| {
        let total: i64 = row.get(0)?;
        let completed: Option<i64> = row.get(1)?;
        Ok((total, completed.unwrap_or(0)))
    }) {
        Ok((total, completed)) => {
            let progress = if total > 0 {
                (completed as f64 / total as f64) * 100.0
            } else {
                0.0
            };
            ApiResponse::ok(ProjectStats {
                total,
                completed,
                progress,
            })
        }
        Err(e) => ApiResponse::err(format!("Query failed: {}", e)),
    }
}

#[cfg(test)]
mod add_project_id_tests {
    //! `add_project` 的主键兜底契约（CLAUDE.md 第 4 条）。
    //!
    //! 回归背景（2026-10-14 实测）：`CoreService::add_project` 走
    //! `serde_json::from_value::<Project>` 严格反序列化，而 `Project.id` 是必填
    //! `String` —— 调用方不传 id 时直接报 `missing field 'id'`。
    //! GUI 由前端 `crypto.randomUUID()` 掩盖了这一点，
    //! 所以这个缺陷只在 CLI / Web / 未来调用方暴露。
    //!
    //! 约定：**传空才兜底生成，非空必须沿用调用方给的**（否则前端 push
    //! 进内存的对象 id 会与库里不一致，后续按 id 更新/删除静默失效 ——
    //! 本会话在 `add_subtask` 上实际踩过）。

    use super::*;

    fn tmp_db(name: &str) -> Database {
        let d = std::env::temp_dir().join(format!("proj_id_{}_{}", name, std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Database::new(&d.join("t.db")).unwrap()
    }

    fn sample(id: &str) -> Project {
        Project {
            id: id.to_string(),
            name: "P".into(),
            description: String::new(),
            color: "#fff".into(),
            repo_path: None,
            branch: None,
            repo_path2: None,
            branch2: None,
            git_url1: None,
            git_url2: None,
            git_repo_id: None,
            git_repo_id2: None,
            category: None,
            created_at: "2026-01-01".into(),
            updated_at: "2026-01-01".into(),
            archived: false,
        }
    }

    #[test]
    fn empty_id_gets_generated() {
        let mut db = tmp_db("empty");
        let r = add_project(&mut db, sample(""));
        assert!(r.success, "空 id 应能落库，实际错误: {:?}", r.error);
        let got = r.data.expect("应返回落库后的记录");
        assert!(!got.id.is_empty(), "应生成非空主键");
        assert!(got.id.starts_with("proj_"), "生成的主键应带 proj_ 前缀，实际 {}", got.id);
    }

    #[test]
    fn caller_id_is_preserved() {
        let mut db = tmp_db("keep");
        let r = add_project(&mut db, sample("my-own-id"));
        assert!(r.success, "错误: {:?}", r.error);
        assert_eq!(
            r.data.unwrap().id,
            "my-own-id",
            "非空 id 必须沿用调用方的（否则前端内存对象与库中 id 不一致，后续更新会静默失效）"
        );
    }

    /// 只生成一个 id，不能把原来那行弄丢（防止误写成"总是覆盖"）。
    #[test]
    fn generated_ids_are_unique() {
        let mut db = tmp_db("uniq");
        let a = add_project(&mut db, sample("")).data.unwrap().id;
        let b = add_project(&mut db, sample("")).data.unwrap().id;
        assert_ne!(a, b, "两次兜底生成的主键必须不同");
    }
}
