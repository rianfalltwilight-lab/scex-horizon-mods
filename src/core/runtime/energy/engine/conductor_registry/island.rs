//! 一个连通分量（岛）和路由搜索的 LRU 缓存。
//! Java: core/runtime/energy/engine/ConductorRegistry.java 的 `Component`、`RouteKey`、`routeCache`

use std::hash::Hasher;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use super::Position;
use crate::core::runtime::energy::engine::conductor_graph::{ConductorGraph, Routes};
use crate::core::runtime::energy::engine::hash::FastMap;

/// 还没有编号的岛。
pub(super) const NO_OFFSET: u32 = u32::MAX;

/// 一个连通分量：它的位置（升序）、面掩码和图。建好之后内容不变；
/// 只有两个原子量会变：编号（建好后由下一次快照给一次）和“还有效”标记。
/// Java: `ConductorRegistry.Component`
#[derive(Debug)]
pub(super) struct Island {
    pub(super) positions: Vec<Position>,
    pub(super) faces: Vec<u8>,
    pub(super) graph: ConductorGraph,
    /// `positions[0]` 的顶点 ID；岛活着的时候不变。
    offset: AtomicU32,
    /// Java 的 `live && current`：第一次碰到它的编辑起为 false，之后不会再变回 true。
    active: AtomicBool,
}

impl Island {
    pub(super) fn new(positions: Vec<Position>, faces: Vec<u8>, graph: ConductorGraph) -> Self {
        Self {
            positions,
            faces,
            graph,
            offset: AtomicU32::new(NO_OFFSET),
            active: AtomicBool::new(true),
        }
    }

    #[inline]
    pub(super) fn offset(&self) -> u32 {
        self.offset.load(Ordering::Relaxed)
    }

    #[inline]
    pub(super) fn set_offset(&self, offset: u32) {
        self.offset.store(offset, Ordering::Relaxed);
    }

    #[inline]
    pub(super) fn is_active(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }

    /// 一次编辑碰到了这个岛（或者它被拆掉了）：从现在起它的路由和路径都不能再用。
    #[inline]
    pub(super) fn end(&self) {
        self.active.store(false, Ordering::Relaxed);
    }
}

/// 一个岛的身份（0.1.11.0，P-3）。按对象身份比较：没被编辑碰过的岛在之后的快照里是同一个岛，
/// 顶点 ID、面掩码和路由搜索都不变，调用方可以拿它当键保存自己的数据。
/// Java: `Snapshot.island` / `Path.component` 返回的 `Object`
#[derive(Clone, Debug)]
pub struct IslandRef(pub(super) Arc<Island>);

impl IslandRef {
    /// 岛里的导体数。
    #[inline]
    pub fn size(&self) -> usize {
        self.0.positions.len()
    }

    /// 这个岛的标签：它最小的顶点 ID。Java: `Snapshot.componentOf`
    #[inline]
    pub fn label(&self) -> u32 {
        self.0.offset()
    }
}

impl PartialEq for IslandRef {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for IslandRef {}

impl std::hash::Hash for IslandRef {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_usize(Arc::as_ptr(&self.0) as usize);
    }
}

/// 缓存的键：岛的槽位和岛内的源顶点。槽位在岛被拆掉时连同它的缓存项一起清掉，所以不会串到新岛上。
/// Java: `RouteKey(Component component, int source)`
pub(super) type RouteKey = (u32, u32);

const NIL: u32 = u32::MAX;

#[derive(Debug)]
struct Node {
    key: RouteKey,
    routes: Option<Arc<Routes>>,
    previous: u32,
    next: u32,
}

/// 按访问顺序排列的路由缓存：读一次就挪到队尾，淘汰从队头开始。查找、插入、删除都是 O(1)。
/// Java: `new LinkedHashMap<RouteKey, ConductorGraph.Routes>(16, .75f, true)`
#[derive(Debug)]
pub(super) struct RouteCache {
    index: FastMap<RouteKey, u32>,
    nodes: Vec<Node>,
    free: Vec<u32>,
    eldest: u32,
    newest: u32,
}

impl Default for RouteCache {
    fn default() -> Self {
        Self {
            index: FastMap::default(),
            nodes: Vec::new(),
            free: Vec::new(),
            eldest: NIL,
            newest: NIL,
        }
    }
}

impl RouteCache {
    #[inline]
    pub(super) fn len(&self) -> usize {
        self.index.len()
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    fn unlink(&mut self, at: u32) {
        let (previous, next) = {
            let node = &self.nodes[at as usize];
            (node.previous, node.next)
        };
        if previous == NIL {
            self.eldest = next;
        } else {
            self.nodes[previous as usize].next = next;
        }
        if next == NIL {
            self.newest = previous;
        } else {
            self.nodes[next as usize].previous = previous;
        }
    }

    fn append(&mut self, at: u32) {
        let newest = self.newest;
        {
            let node = &mut self.nodes[at as usize];
            node.previous = newest;
            node.next = NIL;
        }
        if newest == NIL {
            self.eldest = at;
        } else {
            self.nodes[newest as usize].next = at;
        }
        self.newest = at;
    }

    /// 读一项并把它挪到队尾。
    pub(super) fn get(&mut self, key: RouteKey) -> Option<Arc<Routes>> {
        let at = *self.index.get(&key)?;
        if self.newest != at {
            self.unlink(at);
            self.append(at);
        }
        self.nodes[at as usize].routes.clone()
    }

    /// 放入一项（调用方保证键不在表里）。
    pub(super) fn insert(&mut self, key: RouteKey, routes: Arc<Routes>) {
        let node = Node {
            key,
            routes: Some(routes),
            previous: NIL,
            next: NIL,
        };
        let at = match self.free.pop() {
            Some(at) => {
                self.nodes[at as usize] = node;
                at
            }
            None => {
                self.nodes.push(node);
                self.nodes.len() as u32 - 1
            }
        };
        self.index.insert(key, at);
        self.append(at);
    }

    /// 删掉一项；原来有才返回 true。
    pub(super) fn remove(&mut self, key: RouteKey) -> bool {
        let Some(at) = self.index.remove(&key) else {
            return false;
        };
        self.unlink(at);
        self.nodes[at as usize].routes = None;
        self.free.push(at);
        true
    }

    /// 淘汰最久没用的一项，返回它的键。
    pub(super) fn pop_eldest(&mut self) -> Option<RouteKey> {
        if self.eldest == NIL {
            return None;
        }
        let key = self.nodes[self.eldest as usize].key;
        self.remove(key);
        Some(key)
    }
}
