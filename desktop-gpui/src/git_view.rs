//! W4 Git 仓库管理：对齐 GitRepoList.vue / GitManager.vue（仓库 CRUD、分支、提交历史与 diff、工作区状态）。

use super::bridge::CoreBridge;
use super::ui_style::{card, chip_btn, color, danger_btn, primary_btn, secondary_btn};
use super::w4_state::{
    DiffFile, DiffLineKind, GitStatusSummary, RepoRow, filter_repos, has_local_changes,
    parse_unified_diff,
};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Sizable, h_flex, label::Label, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, AppContext, Context, ElementId, IntoElement, Render, Window, div, px};
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitRow {
    pub hash: String,
    pub author: String,
    pub date: String,
    pub message: String,
    pub file_count: Option<usize>,
}

pub struct GitView {
    bridge: CoreBridge,
    window: AnyWindowHandle,
    pub repos: Vec<RepoRow>,
    query: String,
    query_input: gpui_kit::Entity<InputState>,
    status: String,
    loading: bool,

    // 添加/编辑仓库表单
    form_open: bool,
    form_id: String,
    form_name: gpui_kit::Entity<InputState>,
    form_path: gpui_kit::Entity<InputState>,
    form_remote: gpui_kit::Entity<InputState>,
    confirm_delete: Option<String>,

    // 仓库详情
    active_repo: Option<RepoRow>,
    current_branch: String,
    branches: Vec<String>,
    branch_filter: Option<String>,
    pub commits: Vec<CommitRow>,
    commit_page: usize,
    commit_query: String,
    commit_query_input: gpui_kit::Entity<InputState>,
    status_summary: GitStatusSummary,
    status_files: Vec<String>,
    expanded_commit: Option<String>,
    diff_files: Vec<DiffFile>,
    collapsed_files: std::collections::HashSet<String>,
    new_branch_input: gpui_kit::Entity<InputState>,
    branch_modal: bool,
    confirm_checkout: Option<String>,
    confirm_action: Option<(String, String)>,
}

impl GitView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, bridge: CoreBridge) -> Self {
        let query_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索仓库名称 / 路径 / 远程…"));
        let commit_query_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索提交消息 / 作者 / 哈希…"));
        let new_branch_input = cx.new(|cx| InputState::new(window, cx).placeholder("新分支名称"));
        cx.subscribe(&query_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => { this.query = this.query_input.read(cx).value().to_string(); cx.notify(); }
            _ => {}
        }).detach();
        cx.subscribe(&commit_query_input, |this, _i, ev, cx| match ev {
            InputEvent::Change => { this.commit_query = this.commit_query_input.read(cx).value().to_string(); cx.notify(); }
            _ => {}
        }).detach();
        let mk = |window: &mut Window, cx: &mut Context<Self>, ph: &'static str| cx.new(|cx| InputState::new(window, cx).placeholder(ph));
        Self {
            bridge, window: window.window_handle(), repos: Vec::new(), query: String::new(), query_input,
            status: "正在加载 Git 仓库…".into(), loading: true,
            form_open: false, form_id: String::new(),
            form_name: mk(window, cx, "仓库名称（必填）"),
            form_path: mk(window, cx, "本地仓库路径（必填）"),
            form_remote: mk(window, cx, "远程仓库地址（可选）"),
            confirm_delete: None,
            active_repo: None, current_branch: String::new(), branches: Vec::new(), branch_filter: None,
            commits: Vec::new(), commit_page: 1, commit_query: String::new(), commit_query_input,
            status_summary: GitStatusSummary::default(), status_files: Vec::new(),
            expanded_commit: None, diff_files: Vec::new(), collapsed_files: std::collections::HashSet::new(),
            new_branch_input, branch_modal: false, confirm_checkout: None, confirm_action: None,
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        cx.notify();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, |core| async move {
            let v = core.db_read(|conn| {
                let mut stmt = conn.prepare("SELECT * FROM git_repos ORDER BY lastOpened DESC").map_err(|e| e.to_string())?;
                let rows = stmt.query_map([], |r| {
                    let g = |k: &str| r.get::<_, Option<String>>(k).unwrap_or(None).unwrap_or_default();
                    Ok(json!({"id": g("id"), "name": g("name"), "path": g("path"),
                              "remote": g("remote"), "branch": g("branch"), "lastOpened": g("lastOpened")}))
                }).map_err(|e| e.to_string())?;
                Ok::<Vec<Value>, String>(rows.filter_map(|r| r.ok()).collect::<Vec<Value>>())
            })??;
            Ok(v)
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.loading = false;
                match res {
                    Ok(v) => {
                        this.repos = v.iter().map(RepoRow::from_value).collect();
                        this.status = format!("Git 仓库 {} 个", this.repos.len());
                        if let Some(id) = this.active_repo.as_ref().map(|r| r.id.clone()) {
                            if let Some(r) = this.repos.iter().find(|r| r.id == id).cloned() {
                                this.active_repo = Some(r.clone());
                                this.refresh_repo(&r, cx);
                            }
                        }
                    }
                    Err(e) => this.status = format!("读取 Git 仓库失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    fn set_input(&self, input: &gpui_kit::Entity<InputState>, value: &str, cx: &mut Context<Self>) {
        let input = input.clone();
        let value = value.to_string();
        let _ = self.window.update(cx, |_, window, cx| { input.update(cx, |s, cx| s.set_value(value, window, cx)); });
    }

    pub fn open_add(&mut self, cx: &mut Context<Self>) {
        self.form_id.clear();
        self.form_open = true;
        for i in [&self.form_name, &self.form_path, &self.form_remote] { self.set_input(i, "", cx); }
        cx.notify();
    }

    pub fn open_edit(&mut self, row: RepoRow, cx: &mut Context<Self>) {
        self.form_id = row.id.clone();
        self.form_open = true;
        self.set_input(&self.form_name, &row.name, cx);
        self.set_input(&self.form_path, &row.path, cx);
        self.set_input(&self.form_remote, &row.remote, cx);
        cx.notify();
    }

    pub fn save_form(&mut self, cx: &mut Context<Self>) {
        let name = self.form_name.read(cx).value().trim().to_string();
        let path = self.form_path.read(cx).value().trim().to_string();
        if name.is_empty() || path.is_empty() {
            self.status = "仓库名称和路径不能为空".into();
            cx.notify();
            return;
        }
        let id = if self.form_id.is_empty() { format!("repo_{}", uuid::Uuid::new_v4().simple()) } else { self.form_id.clone() };
        let row = RepoRow {
            id, name, path,
            remote: self.form_remote.read(cx).value().trim().to_string(),
            branch: String::new(), last_opened: chrono::Utc::now().to_rfc3339(),
        };
        let params = row.to_core_params();
        let is_edit = !self.form_id.is_empty();
        self.form_open = false;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            core.db_write_tx(move |conn| {
                if is_edit {
                    conn.execute("UPDATE git_repos SET name=?2, path=?3, remote=?4, lastOpened=?5 WHERE id=?1",
                        rusqlite::params![row.id, row.name, row.path, row.remote, row.last_opened]).map_err(|e| e.to_string())?;
                } else {
                    conn.execute("INSERT INTO git_repos (id,name,path,remote,branch,lastOpened) VALUES (?1,?2,?3,?4,?5,?6)",
                        rusqlite::params![row.id, row.name, row.path, row.remote, row.branch, row.last_opened]).map_err(|e| e.to_string())?;
                }
                Ok(())
            })??;
            let _ = params;
            Ok(())
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res { Ok(_) => "仓库已保存".into(), Err(e) => format!("保存失败: {}", e) };
                this.reload(cx);
            });
        });
    }

    pub fn delete_repo(&mut self, id: String, cx: &mut Context<Self>) {
        self.confirm_delete = None;
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            core.db_write_tx(move |conn| conn.execute("DELETE FROM git_repos WHERE id=?1", rusqlite::params![id]).map_err(|e| e.to_string()))??;
            Ok(())
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res { Ok(_) => "仓库已删除（未触碰磁盘文件）".into(), Err(e) => format!("删除失败: {}", e) };
                this.active_repo = None;
                this.reload(cx);
            });
        });
    }

    pub fn open_repo(&mut self, row: RepoRow, cx: &mut Context<Self>) {
        self.active_repo = Some(row.clone());
        self.branch_filter = None;
        self.expanded_commit = None;
        self.diff_files.clear();
        self.commit_page = 1;
        self.status = format!("打开仓库: {}", row.name);
        self.refresh_repo(&row, cx);
        cx.notify();
    }

    pub fn back_to_list(&mut self, cx: &mut Context<Self>) {
        self.active_repo = None;
        self.expanded_commit = None;
        self.diff_files.clear();
        cx.notify();
    }

    fn refresh_repo(&mut self, row: &RepoRow, cx: &mut Context<Self>) {
        let path = row.path.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            let current = supertool_core::logic::git::git_current_branch(&path).await?;
            let branches = supertool_core::logic::git::git_branches(&path).await?;
            let status = supertool_core::logic::git::git_status(&path).await?;
            let all_commits = supertool_core::logic::git::git_log(&path, Some(200)).await?;
            Ok((current, branches, status, all_commits))
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok((current, branches, status, commits)) => {
                        this.current_branch = current.get("branch").or_else(|| current.get("current")).and_then(Value::as_str).unwrap_or("HEAD").to_string();
                        this.branches = branches.get("branches").and_then(Value::as_array)
                            .map(|a| a.iter().filter_map(|b| {
                                if let Some(s) = b.as_str() { Some(s.to_string()) }
                                else { b.get("name").and_then(Value::as_str).map(str::to_string) }
                            }).collect()).unwrap_or_default();
                        this.status_summary = GitStatusSummary::from_value(&status);
                        this.status_files = status.get("files").and_then(Value::as_array)
                            .map(|a| a.iter().filter_map(|f| f.get("path").and_then(Value::as_str).map(str::to_string)).collect())
                            .unwrap_or_default();
                        let arr = commits.get("commits").and_then(Value::as_array).or_else(|| commits.as_array());
                        this.commits = arr.map(|a| a.iter().map(|c| CommitRow {
                            hash: c.get("hash").and_then(Value::as_str).unwrap_or("").into(),
                            author: c.get("authorName").or_else(|| c.get("author")).and_then(Value::as_str).unwrap_or("").into(),
                            date: c.get("date").and_then(Value::as_str).unwrap_or("").into(),
                            message: c.get("message").and_then(Value::as_str).unwrap_or("").into(),
                            file_count: c.get("fileCount").and_then(Value::as_i64).map(|n| n as usize),
                        }).collect()).unwrap_or_default();
                        this.status = format!("分支 {} · 提交 {} 条 · 工作区改动 {} 项", this.current_branch, this.commits.len(), this.status_summary.total());
                    }
                    Err(e) => this.status = format!("刷新仓库失败: {}", e),
                }
                cx.notify();
            });
        });
    }

    pub fn create_branch(&mut self, cx: &mut Context<Self>) {
        let name = self.new_branch_input.read(cx).value().trim().to_string();
        if name.is_empty() { self.status = "分支名不能为空".into(); cx.notify(); return; }
        let name_cb = name.clone();
        let Some(path) = self.active_repo.as_ref().map(|r| r.path.clone()) else { return };
        self.branch_modal = false;
        self.set_input(&self.new_branch_input, "", cx);
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            supertool_core::logic::git::git_create_branch(&path, &name, None).await
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res { Ok(_) => format!("分支 {} 已创建", name_cb), Err(e) => format!("创建分支失败: {}", e) };
                if let Some(r) = this.active_repo.clone() { this.refresh_repo(&r, cx); }
            });
        });
    }

    pub fn request_checkout(&mut self, branch: String, cx: &mut Context<Self>) {
        if has_local_changes(&self.status_summary) {
            self.confirm_checkout = Some(branch);
            cx.notify();
            return;
        }
        self.perform_checkout(branch, cx);
    }

    pub fn perform_checkout(&mut self, branch: String, cx: &mut Context<Self>) {
        self.confirm_checkout = None;
        let Some(repo) = self.active_repo.clone() else { return };
        let branch_cb = branch.clone();
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            supertool_core::logic::git::git_checkout(&repo.path, &branch).await
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.status = match res { Ok(_) => format!("已切换到分支 {}", branch_cb), Err(e) => format!("切换分支失败: {}", e) };
                if let Some(r) = this.active_repo.clone() { this.refresh_repo(&r, cx); }
            });
        });
    }

    pub fn show_commit_diff(&mut self, hash: String, cx: &mut Context<Self>) {
        let key = hash.chars().take(8).collect::<String>();
        if self.expanded_commit.as_deref() == Some(&key) {
            self.expanded_commit = None;
            self.diff_files.clear();
            cx.notify();
            return;
        }
        self.expanded_commit = Some(key);
        self.diff_files.clear();
        cx.notify();
        let Some(path) = self.active_repo.as_ref().map(|r| r.path.clone()) else { return };
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            supertool_core::logic::git::git_commit_diff(&path, &hash).await
        }, move |res, app| {
            handle.update(app, |this, cx| {
                this.diff_files = match res {
                    Ok(v) => parse_unified_diff(v.get("diff").and_then(Value::as_str).unwrap_or("")),
                    Err(e) => { this.status = format!("读取提交 diff 失败: {}", e); Vec::new() }
                };
                cx.notify();
            });
        });
    }
}

impl Render for GitView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.status.clone();
        let visible = filter_repos(&self.repos, &self.query);

        let mut root = v_flex().size_full().bg(super::ui_style::page_bg()).p_4().gap_3().overflow_y_scrollbar();

        if let Some(repo) = self.active_repo.clone() {
            let q = self.commit_query.to_lowercase();
            let commits: Vec<CommitRow> = self.commits.iter().filter(|c| {
                let branch_ok = self.branch_filter.as_deref().is_none_or(|b| b.is_empty() || self.current_branch == *b);
                branch_ok && (q.is_empty() || c.message.to_lowercase().contains(&q) || c.author.to_lowercase().contains(&q) || c.hash.contains(&q))
            }).take(self.commit_page * 25).cloned().collect();
            let expanded_key = self.expanded_commit.clone();

            root = root
                .child(
                    h_flex().id("git-topbar").justify_between().items_center().gap_3()
                        .child(h_flex().gap_2().items_center()
                            .child(secondary_btn("git-back").xsmall().label("‹ 仓库列表")
                                .on_click(cx.listener(|v, _, _, cx| v.back_to_list(cx))))
                            .child(Label::new(repo.name.clone()).text_xl().text_color(super::ui_style::text_c()).id("git-repo-name"))
                            .child(Label::new(repo.path.clone()).text_xs().text_color(super::ui_style::muted_c()).id("git-repo-path")))
                        .child(h_flex().gap_2()
                            .child(chip_btn("git-branch-btn", format!("⎇ {}", self.current_branch), true)
                                .on_click(cx.listener(|v, _, _, cx| { v.branch_modal = true; cx.notify(); })))
                            .child(secondary_btn("git-refresh").xsmall().label("刷新")
                                .on_click(cx.listener(|v, _, _, cx| {
                                    if let Some(r) = v.active_repo.clone() { v.refresh_repo(&r, cx); }
                                })))),
                )
                // 三栏布局：变更状态 | 分支列表 | 提交历史+diff
                .child(
                    h_flex().id("git-three-columns").gap_3().items_start()
                    // 左栏：工作区改动
                    .child(
                        v_flex().id("git-changes").w(px(260.)).gap_2()
                            .child(card("git-changes-card").flex().flex_col().gap_2()
                                .child(Label::new(format!("变更 ({})", self.status_summary.total())).text_sm().text_color(super::ui_style::text_c()))
                                .children([("已修改", self.status_summary.modified, 0xf59e0b), ("已添加", self.status_summary.added, 0x10b981),
                                    ("已删除", self.status_summary.deleted, 0xf87171), ("未跟踪", self.status_summary.untracked, 0x8b99ad)]
                                    .into_iter().enumerate().map(|(i, (lbl, n, c))| {
                                        h_flex().id(ElementId::Name(format!("git-stat-{}", i).into())).justify_between()
                                            .child(Label::new(lbl).text_xs().text_color(super::ui_style::muted_c()))
                                            .child(Label::new(n.to_string()).text_xs().text_color(color(c)))
                                    }))
                                .when(!self.status_files.is_empty(), |p| p.child(
                                    v_flex().id("git-status-files").gap_1().max_h(px(180.)).overflow_y_scrollbar()
                                        .children(self.status_files.iter().enumerate().map(|(i, f)| {
                                            Label::new(f.clone()).text_xs().text_color(super::ui_style::text_c())
                                                .id(ElementId::Name(format!("git-status-file-{}", i).into()))
                                        })),
                                ))
                                .when(self.status_files.is_empty(), |p| p.child(
                                    Label::new("工作区干净，无未提交改动").text_xs().text_color(super::ui_style::muted_c()).id("git-clean"),
                                ))),
                    )
                    // 中栏：分支树
                    .child(
                        v_flex().id("git-branches-panel").w(px(240.)).gap_2()
                            .child(card("git-branches-card").flex().flex_col().gap_1()
                                .child(h_flex().justify_between().items_center()
                                    .child(Label::new(format!("本地分支 ({})", self.branches.len())).text_sm().text_color(super::ui_style::text_c()))
                                    .child(secondary_btn("git-new-branch").xsmall().label("+ 新建")
                                        .on_click(cx.listener(|v, _, _, cx| { v.branch_modal = true; cx.notify(); }))))
                                .when(self.branches.is_empty(), |p| p.child(
                                    Label::new("没有分支").text_xs().text_color(super::ui_style::muted_c()).id("git-no-branch"),
                                ))
                                .children(self.branches.iter().enumerate().map(|(i, b)| {
                                    let bname = b.clone();
                                    let bname_co = b.clone();
                                    let is_current = *b == self.current_branch;
                                    let is_sel = self.branch_filter.as_deref() == Some(b.as_str());
                                    let bg = if is_current || is_sel { super::ui_style::tinted(0x5fc8f5, 0.18) } else { super::ui_style::card_bg() };
                                    h_flex().id(ElementId::Name(format!("git-branch-row-{}", i).into()))
                                        .gap_2().items_center().px_2().py_1().rounded(px(4.)).bg(bg)
                                        .child(Label::new(if is_current { "★" } else { "⎇" }).text_xs().text_color(color(if is_current { 0xfbbf24 } else { 0x8b99ad })))
                                        .child(Label::new(b.clone()).text_xs().text_color(super::ui_style::text_c()).flex_1())
                                        .when(!is_current, |q| q.child(secondary_btn(ElementId::Name(format!("git-co-{}", i).into())).xsmall().label("切换")
                                            .on_click(cx.listener(move |v, _, _, cx| v.request_checkout(bname_co.clone(), cx)))))
                                        .on_click(cx.listener(move |v, _, _, cx| {
                                            v.branch_filter = Some(bname.clone());
                                            cx.notify();
                                        }))
                                }))),
                    )
                    // 右栏：提交历史 + diff
                    .child(
                        v_flex().id("git-log-panel").flex_1().gap_2()
                            .child(card("git-log-toolbar").flex().items_center().gap_2()
                                .child(Label::new(format!("提交历史 ({})", commits.len())).text_sm().text_color(super::ui_style::text_c()))
                                .child(Input::new(&self.commit_query_input).w(px(240.)))
                                .when(self.branch_filter.is_some(), |q| q.child(secondary_btn("git-clear-branch-filter").xsmall().label("清除分支筛选")
                                    .on_click(cx.listener(|v, _, _, cx| { v.branch_filter = None; cx.notify(); })))),
                            )
                            .when(commits.is_empty(), |p| p.child(card("git-log-empty").py_8().flex().justify_center()
                                .child(Label::new("暂无提交记录").text_sm().text_color(super::ui_style::muted_c()))))
                            .children(commits.iter().enumerate().map(|(i, c)| {
                                let key: String = c.hash.chars().take(8).collect();
                                let is_open = expanded_key.as_deref() == Some(&key);
                                let h = c.hash.clone();
                                let mut node = v_flex().id(ElementId::Name(format!("git-commit-{}", i).into()))
                                    .gap_1().p_2().rounded(px(6.)).bg(super::ui_style::card_bg())
                                    .child(h_flex().gap_3().items_center()
                                        .child(Label::new(key.clone()).text_xs().text_color(color(0x5fc8f5)))
                                        .child(Label::new(c.author.clone()).text_xs().text_color(super::ui_style::muted_c()))
                                        .child(Label::new(c.date.chars().take(16).collect::<String>()).text_xs().text_color(super::ui_style::muted_c()))
                                        .when_some(c.file_count, |p, fc| p.child(Label::new(format!("{} 文件", fc)).text_xs().text_color(super::ui_style::muted_c())))
                                        .child(div().flex_1())
                                        .child(secondary_btn(ElementId::Name(format!("git-diff-toggle-{}", i).into())).xsmall()
                                            .label(if is_open { "收起 diff" } else { "查看 diff" })
                                            .on_click(cx.listener(move |v, _, _, cx| {
                                                v.show_commit_diff(h.clone(), cx);
                                            }))))
                                    .child(Label::new(c.message.clone()).text_sm().text_color(super::ui_style::text_c()));
                                if is_open {
                                    node = node.child(
                                        v_flex().id("git-diff-files").gap_2().mt_2().max_h(px(420.)).overflow_y_scrollbar()
                                            .children(self.diff_files.iter().enumerate().map(|(fi, file)| {
                                                let collapsed = self.collapsed_files.contains(&file.path);
                                                let fpath = file.path.clone();
                                                let mut fnode = v_flex().id(ElementId::Name(format!("git-diff-file-{}", fi).into()))
                                                    .gap_1().rounded(px(4.)).border_1().border_color(super::ui_style::border_c())
                                                    .child(h_flex().id(ElementId::Name(format!("git-diff-fhead-{}", fi).into())).gap_2().items_center().px_2().py_1()
                                                        .bg(super::ui_style::card_bg())
                                                        .child(Label::new(if collapsed { "▸" } else { "▾" }).text_xs().text_color(super::ui_style::muted_c()))
                                                        .child(Label::new(file.path.clone()).text_xs().text_color(super::ui_style::text_c()).flex_1())
                                                        .child(Label::new(format!("+{} -{}", file.added, file.removed)).text_xs()
                                                            .text_color(color(0x10b981)))
                                                        .on_click(cx.listener(move |v, _, _, cx| {
                                                            if collapsed { v.collapsed_files.remove(&fpath); } else { v.collapsed_files.insert(fpath.clone()); }
                                                            cx.notify();
                                                        })));
                                                if !collapsed {
                                                    fnode = fnode.child(
                                                        v_flex().id(ElementId::Name(format!("git-diff-body-{}", fi).into()))
                                                            .children(file.lines.iter().enumerate().map(|(li, l)| {
                                                                let (bg, fg, sign) = match l.kind {
                                                                    DiffLineKind::Add => { let (b, f) = super::ui_style::diff_add_c(); (b, f, "+") },
                                                                    DiffLineKind::Del => { let (b, f) = super::ui_style::diff_del_c(); (b, f, "-") },
                                                                    DiffLineKind::Hunk => { let (b, f) = super::ui_style::diff_hunk_c(); (b, f, "@") },
                                                                    DiffLineKind::Context => (super::ui_style::diff_context_c(), super::ui_style::fg_c(), " "),
                                                                };
                                                                let old_no = l.old_no.map(|n| n.to_string()).unwrap_or_default();
                                                                let new_no = l.new_no.map(|n| n.to_string()).unwrap_or_default();
                                                                h_flex().id(ElementId::Name(format!("git-dl-{}-{}", fi, li).into()))
                                                                    .gap_2().px_2().bg(bg)
                                                                    .child(Label::new(format!("{:>4}", old_no)).text_xs().text_color(super::ui_style::code_muted_c()))
                                                                    .child(Label::new(format!("{:>4}", new_no)).text_xs().text_color(super::ui_style::code_muted_c()))
                                                                    .child(Label::new(sign).text_xs().text_color(fg))
                                                                    .child(Label::new(l.text.clone()).text_xs().text_color(fg).flex_1())
                                                            })),
                                                    );
                                                }
                                                fnode
                                            })),
                                    );
                                }
                                node
                            }))
                            .when(commits.len() >= self.commit_page * 25, |p| p.child(
                                secondary_btn("git-load-more").label("加载更多提交")
                                    .on_click(cx.listener(|v, _, _, cx| { v.commit_page += 1; cx.notify(); })),
                            )),
                    ),
                );

            if self.branch_modal {
                root = root.child(
                    card("git-branch-modal").flex().flex_col().gap_2()
                        .child(Label::new("新建分支").text_base().text_color(super::ui_style::text_c()))
                        .child(h_flex().gap_2()
                            .child(Input::new(&self.new_branch_input).w(px(280.)))
                            .child(primary_btn("git-branch-create").label("创建")
                                .on_click(cx.listener(|v, _, _, cx| v.create_branch(cx))))
                            .child(secondary_btn("git-branch-cancel").label("取消")
                                .on_click(cx.listener(|v, _, _, cx| { v.branch_modal = false; cx.notify(); })))),
                );
            }
            if let Some(branch) = self.confirm_checkout.clone() {
                root = root.child(
                    card("git-checkout-confirm").flex().flex_col().gap_2()
                        .child(Label::new(format!("工作区存在未提交改动（{} 项），切换分支到 {} 可能覆盖改动。确认继续？", self.status_summary.total(), branch))
                            .text_sm().text_color(color(0xf59e0b)))
                        .child(h_flex().gap_2()
                            .child(danger_btn("git-checkout-yes").label("确认切换")
                                .on_click(cx.listener(move |v, _, _, cx| v.perform_checkout(branch.clone(), cx))))
                            .child(secondary_btn("git-checkout-no").label("取消")
                                .on_click(cx.listener(|v, _, _, cx| { v.confirm_checkout = None; cx.notify(); })))),
                );
            }
            return root.child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()));
        }

        root
            .child(
                h_flex().id("git-list-header").justify_between().items_center()
                    .child(div().id("git-list-header-text").flex().flex_col().gap_1()
                        .child(Label::new("代码").text_xs().text_color(super::ui_style::muted_c()))
                        .child(Label::new("Git 仓库").text_xl().text_color(super::ui_style::text_c()))
                        .child(Label::new("仓库登记、分支与提交浏览；CI/CD 配置的来源").text_sm().text_color(super::ui_style::muted_c())))
                    .child(secondary_btn("git-scan").label("扫描本地目录")
                        .on_click(cx.listener(|v, _, _, cx| v.scan_local(cx))))
                    .child(primary_btn("git-add").label("+ 添加仓库")
                        .on_click(cx.listener(|v, _, _, cx| v.open_add(cx)))),
            )
            .when(self.form_open, |p| p.child(
                card("git-form-card").flex().flex_col().gap_2()
                    .child(Label::new(if self.form_id.is_empty() { "添加仓库" } else { "编辑仓库" }).text_base().text_color(super::ui_style::text_c()))
                    .child(Input::new(&self.form_name))
                    .child(Input::new(&self.form_path))
                    .child(Input::new(&self.form_remote))
                    .child(h_flex().gap_2()
                        .child(primary_btn("git-form-save").label("保存").on_click(cx.listener(|v, _, _, cx| v.save_form(cx))))
                        .child(secondary_btn("git-form-cancel").label("取消")
                            .on_click(cx.listener(|v, _, _, cx| { v.form_open = false; cx.notify(); })))),
            ))
            .child(card("git-search-bar").flex().items_center().gap_2()
                .child(Input::new(&self.query_input).flex_1())
                .child(Label::new(format!("{} 个仓库", visible.len())).text_xs().text_color(super::ui_style::muted_c())))
            .when(visible.is_empty(), |p| p.child(card("git-empty").py_10().flex().flex_col().items_center().gap_2()
                .child(Label::new(if self.loading { "加载中…" } else { "暂无 Git 仓库" }).text_base().text_color(super::ui_style::muted_c()))
                .child(primary_btn("git-empty-add").label("+ 添加仓库").on_click(cx.listener(|v, _, _, cx| v.open_add(cx))))))
            .children(visible.iter().enumerate().map(|(i, r)| {
                let rid = r.id.clone();
                let edit_row = r.clone();
                let open_row = r.clone();
                let row = card(ElementId::Name(format!("git-repo-row-{}", i).into())).flex().items_center().gap_4()
                    .child(div().id(ElementId::Name(format!("git-repo-main-{}", i).into())).flex_1().flex().flex_col().gap_1()
                        .child(h_flex().gap_2().items_center()
                            .child(Label::new("⎇").text_color(color(0x5fc8f5)))
                            .child(Label::new(r.name.clone()).text_sm().text_color(super::ui_style::text_c())))
                        .child(Label::new(r.path.clone()).text_xs().text_color(super::ui_style::muted_c()))
                        .when(!r.remote.is_empty(), |q| q.child(Label::new(r.remote.clone()).text_xs().text_color(super::ui_style::muted_c())))
                        .when(!r.branch.is_empty(), |q| q.child(Label::new(format!("分支: {}", r.branch)).text_xs().text_color(color(0x5fc8f5)))))
                    .child(h_flex().gap_1()
                        .child(primary_btn(ElementId::Name(format!("git-open-{}", i).into())).xsmall().label("打开")
                            .on_click(cx.listener(move |v, _, _, cx| v.open_repo(open_row.clone(), cx))))
                        .child(secondary_btn(ElementId::Name(format!("git-edit-{}", i).into())).xsmall().label("编辑")
                            .on_click(cx.listener(move |v, _, _, cx| v.open_edit(edit_row.clone(), cx))))
                        .child(danger_btn(ElementId::Name(format!("git-del-{}", i).into())).xsmall().label("删除")
                            .on_click(cx.listener(move |v, _, _, cx| v.confirm_delete = Some(rid.clone())))));
                if self.confirm_delete.as_deref() == Some(r.id.as_str()) {
                    let did = r.id.clone();
                    row.child(h_flex().gap_2().items_center()
                        .child(Label::new("确认删除此仓库登记？").text_xs().text_color(color(0xf87171)))
                        .child(danger_btn(ElementId::Name(format!("git-del-yes-{}", i).into())).xsmall().label("确认")
                            .on_click(cx.listener(move |v, _, _, cx| v.delete_repo(did.clone(), cx))))
                        .child(secondary_btn(ElementId::Name(format!("git-del-no-{}", i).into())).xsmall().label("取消")
                            .on_click(cx.listener(|v, _, _, cx| v.confirm_delete = None))))
                } else { row }
            }))
            .child(Label::new(status).text_xs().text_color(super::ui_style::muted_c()))
    }
}

impl GitView {
    fn scan_local(&mut self, cx: &mut Context<Self>) {
        let handle = cx.entity().clone();
        let bridge = self.bridge.clone();
        bridge.request(cx, move |core| async move {
            let dirs = core.db_read(|conn| {
                let mut stmt = conn.prepare("SELECT path FROM git_repos").map_err(|e| e.to_string())?;
                let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
                Ok::<Vec<String>, String>(rows.filter_map(|r| r.ok()).collect::<Vec<String>>())
            })??;
            let found = supertool_core::logic::git::scan_local_repos(None).unwrap_or_default();
            Ok((found, dirs))
        }, move |res, app| {
            handle.update(app, |this, cx| {
                match res {
                    Ok((found, existing)) => {
                        let n = found.len();
                        this.status = format!("扫描发现 {} 个本地 Git 仓库（已登记 {} 个）", n, existing.len());
                        for r in found {
                            let path = r.get("path").and_then(Value::as_str).unwrap_or("").to_string();
                            let name = r.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                            if path.is_empty() || existing.iter().any(|e| e == &path) || this.repos.iter().any(|e| e.path == path) { continue; }
                            this.repos.push(RepoRow { id: format!("repo_{}", uuid::Uuid::new_v4().simple()), name, path, remote: String::new(), branch: String::new(), last_opened: String::new() });
                        }
                    }
                    Err(e) => this.status = format!("扫描失败: {}", e),
                }
                cx.notify();
            });
        });
    }
}
