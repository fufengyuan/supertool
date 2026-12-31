//! 对齐原版 `tabStore` 的具名可关闭 Tab 状态机（纯逻辑，可单测）。

use crate::shell::NavId;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TabKind {
    Main(NavId),
    Terminal { index: usize, title: String },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenTabs {
    pub tabs: Vec<TabKind>,
    pub active: usize,
}

impl OpenTabs {
    pub fn new() -> Self {
        Self {
            tabs: vec![TabKind::Main(NavId::Overview)],
            active: 0,
        }
    }

    /// 点击侧栏主模块：已打开则聚焦，否则打开具名 Tab；不重复堆同模块。
    pub fn open_or_focus_main(&mut self, nav: NavId) {
        if let Some(idx) = self.tabs.iter().position(|t| *t == TabKind::Main(nav)) {
            self.active = idx;
        } else {
            self.tabs.push(TabKind::Main(nav));
            self.active = self.tabs.len() - 1;
        }
    }

    pub fn open_terminal(&mut self, index: usize, title: String) {
        self.tabs.push(TabKind::Terminal { index, title });
        self.active = self.tabs.len() - 1;
    }

    pub fn select(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.active = index;
        }
    }

    /// 重命名指定终端会话 Tab 的标题。
    pub fn rename_terminal(&mut self, index: usize, title: String) {
        if let Some(TabKind::Terminal { title: t, .. }) = self
            .tabs
            .iter_mut()
            .find(|t| matches!(t, TabKind::Terminal { index: i, .. } if *i == index))
        {
            *t = title;
        }
    }

    /// 关闭指定 Tab：关闭激活 Tab 时切到相邻 Tab；全关光时保底回到「综合看板」。
    pub fn close(&mut self, index: usize) -> Option<TabKind> {
        if index >= self.tabs.len() {
            return None;
        }
        let removed = self.tabs.remove(index);
        if self.tabs.is_empty() {
            self.tabs.push(TabKind::Main(NavId::Overview));
            self.active = 0;
            return Some(removed);
        }
        if self.active > index {
            self.active -= 1;
        } else if self.active == index {
            self.active = index.min(self.tabs.len() - 1);
        }
        Some(removed)
    }

    /// 关闭终端会话时按会话序号移除对应 Tab（不清空主模块 Tab）。
    #[allow(dead_code)]
    pub fn close_terminal(&mut self, index: usize) {
        if let Some(pos) = self.tabs.iter().position(|t| matches!(t, TabKind::Terminal { index: i, .. } if *i == index)) {
            let _ = self.close(pos);
        }
    }

    pub fn active_main(&self) -> Option<NavId> {
        match self.tabs.get(self.active) {
            Some(TabKind::Main(nav)) => Some(*nav),
            _ => None,
        }
    }

    pub fn active_terminal(&self) -> Option<usize> {
        match self.tabs.get(self.active) {
            Some(TabKind::Terminal { index, .. }) => Some(*index),
            _ => None,
        }
    }

    pub fn label(&self, index: usize) -> String {
        match self.tabs.get(index) {
            Some(TabKind::Main(nav)) => nav.label().to_string(),
            Some(TabKind::Terminal { title, .. }) => title.clone(),
            None => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_focus_and_no_duplicates() {
        let mut t = OpenTabs::new();
        t.open_or_focus_main(NavId::Servers);
        assert_eq!(t.tabs.len(), 2);
        assert_eq!(t.active, 1);
        assert_eq!(t.active_main(), Some(NavId::Servers));
        t.open_or_focus_main(NavId::Todos);
        assert_eq!(t.tabs.len(), 3);
        t.open_or_focus_main(NavId::Servers);
        assert_eq!(t.tabs.len(), 3, "重复点击不新增 Tab");
        assert_eq!(t.active, 1);
    }

    #[test]
    fn close_active_switches_to_neighbor_and_falls_back_to_overview() {
        let mut t = OpenTabs::new();
        t.open_or_focus_main(NavId::Todos);
        t.open_or_focus_main(NavId::Servers);
        assert_eq!(t.active, 2);
        t.close(2);
        assert_eq!(t.tabs.len(), 2);
        assert_eq!(t.active, 1);
        assert_eq!(t.active_main(), Some(NavId::Todos));
        t.close(0);
        assert_eq!(t.active, 0);
        t.close(0);
        assert_eq!(t.tabs.len(), 1);
        assert_eq!(t.active_main(), Some(NavId::Overview), "全关光保底综合看板");
    }

    #[test]
    fn terminal_tabs_coexist_with_named_main_tabs() {
        let mut t = OpenTabs::new();
        t.open_or_focus_main(NavId::Servers);
        t.open_terminal(0, "终端 local · 1".into());
        assert_eq!(t.active_terminal(), Some(0));
        t.select(1);
        assert_eq!(t.active_main(), Some(NavId::Servers));
        t.close_terminal(0);
        assert_eq!(t.tabs.len(), 2);
        assert_eq!(t.active_main(), Some(NavId::Servers));
    }
}
