//! 连接列表显示缓存的数据形状：页面计算一次，渲染与连接计数复用。

use std::rc::Rc;

use crate::backend::config::ConnsSort;

pub(crate) struct ConnRowData {
    pub(crate) id: String,
    pub(crate) target_text: String,
    pub(crate) detail_aria: String,
    pub(crate) path_text: String,
    pub(crate) network: String,
    pub(crate) down: f64,
    pub(crate) up: f64,
    pub(crate) total: u64,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ConnViewKey {
    pub(crate) revision: u64,
    pub(crate) query: String,
    pub(crate) hide_enabled: bool,
    pub(crate) hide_query: String,
    pub(crate) sort: ConnsSort,
    pub(crate) desc: bool,
}

pub(crate) struct ConnRowsCache {
    pub(crate) key: ConnViewKey,
    pub(crate) rows: Rc<Vec<ConnRowData>>,
    pub(crate) matched: usize,
}
