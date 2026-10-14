use crate::output::{print_error, print_json, print_success};
use crate::runtime::CliRuntime;
use anyhow::{Result, anyhow};

pub async fn cmd_weekly(
    runtime: &mut CliRuntime,
    action: &crate::types::WeeklyCommands,
) -> Result<()> {
    use crate::types::WeeklyCommands;
    match action {
        WeeklyCommands::List { limit, json } => {
            let result = runtime
                .core
                .get_weekly_reports(*limit)
                .await
                .map_err(|e| anyhow!(e))?;
            if *json || runtime.json_mode {
                print_json(&result);
            } else {
                print_weekly_list(&result);
            }
        }
        WeeklyCommands::Show { id, json } => {
            let result = runtime
                .core
                .get_weekly_report(*id)
                .await
                .map_err(|e| anyhow!(e))?;
            if *json || runtime.json_mode {
                print_json(&result);
            } else {
                print_weekly_detail(&result);
            }
        }
        WeeklyCommands::Save {
            title,
            content,
            start_date,
            end_date,
        } => {
            // ★ 键名必须是 `weekStart` / `weekEnd`（core 与表都用这两个名字）。
            //
            // 原先发的是 `startDate` / `endDate` —— core 读不到，
            // `params["weekStart"].as_str().unwrap_or("")` 一律兜底成空串，
            // 于是**周报以空 weekStart 落库**：
            //   · 下次启动时 `DELETE ... weekStart = ''` 把它删掉
            //     （等于用户写完就丢，我排查时就看到 0 行）；
            //   · 即便没被删，`weekly list` 的按周 upsert 也会全部撞在
            //     同一个空 weekStart 上互相覆盖。
            //
            // 另：`title` 也是幻影字段 —— 表里根本没有 title 列
            // （id/weekStart/weekEnd/content/createdAt），
            // core 忽略它；而 `print_weekly_list` 又去读 `title`，
            // 所以列表标题永远空白。是否要真正支持标题属产品决策。
            let data = serde_json::json!({
                "title": title, "content": content,
                "weekStart": start_date.as_deref().unwrap_or(""),
                "weekEnd": end_date.as_deref().unwrap_or(""),
                "createdAt": chrono::Utc::now().to_rfc3339(),
            });
            let result = runtime
                .core
                .save_weekly_report(data)
                .await
                .map_err(|e| anyhow!(e))?;
            // Core returns {id} on success
            if result.get("id").is_some() {
                print_success(&format!("周报已保存: {}", title));
            } else {
                print_error(&format!("保存失败: {}", result));
            }
        }
    }
    Ok(())
}

fn print_weekly_list(result: &serde_json::Value) {
    if let Some(arr) = result.as_array() {
        if arr.is_empty() {
            println!("暂无周报");
            return;
        }
        for (i, r) in arr.iter().enumerate() {
            let title = r.get("title").and_then(|v| v.as_str()).unwrap_or("");
            let date = r.get("createdAt").and_then(|v| v.as_str()).unwrap_or("");
            println!("\x1b[1;36m[{}]\x1b[0m {}  {}", i + 1, title, date);
        }
    }
}

fn print_weekly_detail(result: &serde_json::Value) {
    let title = result.get("title").and_then(|v| v.as_str()).unwrap_or("");
    let content = result.get("content").and_then(|v| v.as_str()).unwrap_or("");
    let start = result
        .get("weekStart")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let end = result.get("weekEnd").and_then(|v| v.as_str()).unwrap_or("");
    println!("\x1b[1;36m===== {}\x1b[0m", title);
    if !start.is_empty() {
        println!("周期: {} ~ {}", start, end);
    }
    println!("\n{}", content);
}
