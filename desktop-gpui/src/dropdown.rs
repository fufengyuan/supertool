//! Fluent 2 / IBM Carbon 标准下拉框封装：基于 gpui-component `Select`（真实 `<select>` 语义），
//! 禁止用 chips 自造替代控件。

use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::IndexPath;
use gpui_kit::{App, AppContext, Context, ElementId, Entity, Render, Styled, Window, px};

pub type DropdownState = Entity<SelectState<SearchableVec<String>>>;

pub struct Dropdown {
    pub options: Vec<String>,
    pub state: DropdownState,
}

impl Dropdown {
    pub fn new(
        options: Vec<String>,
        selected: Option<usize>,
        window: &mut Window,
        cx: &mut Context<impl Render>,
    ) -> Self {
        let delegate = SearchableVec::new(options.clone());
        let initial = selected.map(IndexPath::new);
        let state = cx.new(|cx| {
            let mut state = SelectState::new(delegate, initial, window, cx);
            // gpui-component 的 SelectState::new 只设置 list 选中项，不填充
            // state.selection，导致预选值显示为 placeholder；显式设置一次。
            if let Some(ix) = initial {
                state.set_selected_index(Some(ix), window, cx);
            }
            state
        });
        Self { options, state }
    }

    pub fn element(&self, id: impl Into<ElementId>, width: f32) -> Select<SearchableVec<String>> {
        Select::new(&self.state).id(id).w(px(width)).placeholder("请选择")
    }

    pub fn selected(&self, cx: &App) -> Option<String> {
        let idx = self.state.read(cx).selected_index(cx)?;
        self.options.get(idx.row).cloned()
    }
}

pub fn on_select_confirm<T: Render, F>(state: &DropdownState, cx: &mut Context<T>, f: F)
where
    F: Fn(&mut T, Option<String>, &mut Context<T>) + 'static,
{
    cx.subscribe(state, move |this, _, ev: &SelectEvent<SearchableVec<String>>, cx| {
        if let SelectEvent::Confirm(v) = ev {
            f(this, v.clone(), cx);
        }
    })
    .detach();
}
