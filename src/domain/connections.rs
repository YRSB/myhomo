//! 连接列表显示缓存的数据形状：页面计算一次，渲染与连接计数复用。

use std::rc::Rc;

use crate::backend::config::ConnsSort;

/// 连接行第二行的三段式路径：进程/来源、规则、中间代理组与最终出口。
/// 链首与规则同名时已在构造处去重；`egress` 为空表示连接没有链。
pub(crate) struct ConnPathParts {
    pub(crate) process: String,
    pub(crate) rule: String,
    pub(crate) groups: Vec<String>,
    pub(crate) egress: String,
}

pub(crate) struct ConnRowData {
    pub(crate) id: String,
    pub(crate) target_text: String,
    pub(crate) detail_aria: String,
    pub(crate) path: ConnPathParts,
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
    /// 被排除规则隐藏的连接数，与搜索词无关。
    pub(crate) excluded: usize,
}
