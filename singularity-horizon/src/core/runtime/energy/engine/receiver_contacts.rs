//! 一次结算里接收方的接触点：先按接收方顺序，再按面的顺序。
//! Java: core/runtime/energy/engine/ReceiverContacts.java
//!
//! 一个接收方可以直接贴着源（“直连”，按位置查），也可以经它输入面旁边的导线接进某个分量
//! （“有线”，按分量标签查）。[`Candidates`] 把两种来源按接收方序号归并。
//!
//! 和 Java 的差别：Java 版绑定在一个快照上，每次读都检查快照是否过期，换快照要 `rebase`。
//! 这里的索引不持有快照：它里面的标签和顶点 ID 只对建索引时还有效的岛成立
//! （用 [`ConductorRegistry::is_current_island`](super::conductor_registry::ConductorRegistry::is_current_island)
//! 判断），岛结束之后由调用方重建。

use super::conductor_registry::{Position, RegistryError, Snapshot};
use super::consts::ALL_FACES;
use super::hash::FastMap;

/// 一个接收方：它的位置和能输入的面。Java: `ReceiverContacts.Endpoint`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Endpoint {
    position: Position,
    inputs: u8,
}

impl Endpoint {
    /// `inputs` 是面掩码（下、上、北、南、西、东）。Java 对多余的位抛 "Invalid input faces"，这里返回 `None`。
    #[inline]
    pub const fn new(position: Position, inputs: u8) -> Option<Self> {
        if inputs & !ALL_FACES != 0 {
            return None;
        }
        Some(Self { position, inputs })
    }

    #[inline]
    pub const fn position(self) -> Position {
        self.position
    }

    #[inline]
    pub const fn inputs(self) -> u8 {
        self.inputs
    }
}

/// 接收方 `receiver` 经 `position` 处的导线（顶点 `vertex`）接进电网。Java: `ReceiverContacts.Contact`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Contact {
    pub receiver: u32,
    pub position: Position,
    pub vertex: u32,
}

/// Java: `ReceiverContacts`
#[derive(Clone, Debug, Default)]
pub struct ReceiverContacts {
    /// 位置 → `direct_list` 里的一段；分量 → `wired_list` 里的一段。两张表的值都是（起点，终点），
    /// 不是各自的数组：每个 tick 都要重建，嵌套的数组每次重建都要重新分配。
    direct: FastMap<Position, (u32, u32)>,
    wired: FastMap<u32, (u32, u32)>,
    direct_list: Vec<u32>,
    wired_list: Vec<Contact>,
    /// 重建时用的排序缓冲：（位置，接收方）和（分量，登记次序，接触点）。
    direct_order: Vec<(Position, u32)>,
    wired_order: Vec<(u32, u32, Contact)>,
}

/// 把按键排好序的一列分成每个键一段，记进 `ranges`。
fn index_runs<K: Copy + Eq + std::hash::Hash>(
    ranges: &mut FastMap<K, (u32, u32)>,
    keys: impl Iterator<Item = K>,
) {
    let mut run: Option<(K, u32)> = None;
    let mut end = 0u32;
    for key in keys {
        match run {
            Some((current, _)) if current == key => {}
            Some((current, start)) => {
                ranges.insert(current, (start, end));
                run = Some((key, end));
            }
            None => run = Some((key, end)),
        }
        end += 1;
    }
    if let Some((current, start)) = run {
        ranges.insert(current, (start, end));
    }
}

impl ReceiverContacts {
    /// Java: `new ReceiverContacts(snapshot, receivers)`
    pub fn new(snapshot: &Snapshot<'_>, receivers: &[Endpoint]) -> Result<Self, RegistryError> {
        let mut contacts = Self::default();
        contacts.rebuild(snapshot, receivers)?;
        Ok(contacts)
    }

    /// 重新建索引，尽量沿用已有的表。
    pub fn rebuild(
        &mut self,
        snapshot: &Snapshot<'_>,
        receivers: &[Endpoint],
    ) -> Result<(), RegistryError> {
        self.direct.clear();
        self.wired.clear();
        self.direct_list.clear();
        self.wired_list.clear();
        self.direct_order.clear();
        self.wired_order.clear();
        for (receiver, endpoint) in receivers.iter().enumerate() {
            let receiver = receiver as u32;
            self.direct_order.push((endpoint.position, receiver));
            for face in 0..6u8 {
                if endpoint.inputs & (1 << face) == 0 {
                    continue;
                }
                let Some(at) = endpoint.position.adjacent(face) else {
                    continue;
                };
                // 导线朝着接收方的那一面（face 的对面）也要开着。
                if !snapshot.contains(at) || !snapshot.permits(at, face ^ 1)? {
                    continue;
                }
                let contact = Contact {
                    receiver,
                    position: at,
                    vertex: snapshot.vertex(at)?,
                };
                let order = self.wired_order.len() as u32;
                self.wired_order
                    .push((snapshot.component_of(at)?, order, contact));
            }
        }
        // 每个键里保持登记的次序（接收方升序，同一个接收方按面）：排序键带着次序，所以不稳定排序
        // 就够了，不用稳定排序的临时内存。
        self.direct_order.sort_unstable();
        self.wired_order
            .sort_unstable_by_key(|&(component, order, _)| (component, order));
        self.direct_list
            .extend(self.direct_order.iter().map(|&(_, receiver)| receiver));
        self.wired_list
            .extend(self.wired_order.iter().map(|&(_, _, contact)| contact));
        index_runs(
            &mut self.direct,
            self.direct_order.iter().map(|&(position, _)| position),
        );
        index_runs(
            &mut self.wired,
            self.wired_order.iter().map(|&(component, _, _)| component),
        );
        Ok(())
    }

    /// 在 `position` 上的接收方（序号升序）。Java: `at(position)`
    #[inline]
    pub fn at(&self, position: Position) -> &[u32] {
        match self.direct.get(&position) {
            Some(&(start, end)) => &self.direct_list[start as usize..end as usize],
            None => &[],
        }
    }

    /// 接进分量 `component` 的接触点（按接收方、再按面）。Java: `inComponent(component)`
    #[inline]
    pub fn in_component(&self, component: u32) -> &[Contact] {
        match self.wired.get(&component) {
            Some(&(start, end)) => &self.wired_list[start as usize..end as usize],
            None => &[],
        }
    }

    /// 把直连和有线的接收方按登记顺序归并。Java: `candidates(position, component)`
    #[inline]
    pub fn candidates(&self, position: Position, component: u32) -> Candidates<'_> {
        Candidates {
            direct: self.at(position),
            wired: self.in_component(component),
            direct_index: 0,
            wire_index: 0,
            first_contact: 0,
            contact_end: 0,
            receiver: 0,
            direct_contact: false,
        }
    }
}

/// Java: `ReceiverContacts.Candidates`
#[derive(Clone, Debug)]
pub struct Candidates<'a> {
    direct: &'a [u32],
    wired: &'a [Contact],
    direct_index: usize,
    wire_index: usize,
    first_contact: usize,
    contact_end: usize,
    receiver: u32,
    direct_contact: bool,
}

impl<'a> Candidates<'a> {
    /// Java: `hasWiredContacts()`
    #[inline]
    pub fn has_wired_contacts(&self) -> bool {
        !self.wired.is_empty()
    }

    /// 走到下一个接收方；没有了返回 false。Java: `next()`
    /// （不叫 `next`：它不是 `Iterator::next`，走到的接收方要用下面几个方法读。）
    pub fn advance(&mut self) -> bool {
        if self.direct_index == self.direct.len() && self.wire_index == self.wired.len() {
            return false;
        }
        let direct_receiver = self.direct.get(self.direct_index).copied();
        let wire_receiver = self
            .wired
            .get(self.wire_index)
            .map(|contact| contact.receiver);
        self.receiver = match (direct_receiver, wire_receiver) {
            (Some(direct), Some(wire)) => direct.min(wire),
            (Some(only), None) | (None, Some(only)) => only,
            (None, None) => return false,
        };
        self.direct_contact = direct_receiver == Some(self.receiver);
        if self.direct_contact {
            self.direct_index += 1;
        }
        self.first_contact = self.wire_index;
        while self
            .wired
            .get(self.wire_index)
            .is_some_and(|contact| contact.receiver == self.receiver)
        {
            self.wire_index += 1;
        }
        self.contact_end = self.wire_index;
        true
    }

    /// 当前的接收方。Java: `receiver()`
    #[inline]
    pub fn receiver(&self) -> u32 {
        self.receiver
    }

    /// 当前的接收方直接贴着源。Java: `direct()`
    #[inline]
    pub fn direct(&self) -> bool {
        self.direct_contact
    }

    /// 当前接收方的有线接触点。Java: `contactCount()` + `contact(index)`
    #[inline]
    pub fn contacts(&self) -> &'a [Contact] {
        &self.wired[self.first_contact..self.contact_end]
    }
}

#[cfg(test)]
mod tests {
    use super::super::conductor_registry::ConductorRegistry;
    use super::*;

    fn p(x: i32, y: i32, z: i32) -> Position {
        Position::new(x, y, z)
    }

    // 这个类没有直接的 GameTest（引擎每次结算在内部建它）。期望值按 Java 源码的构造函数手算：
    //   对每个接收方、每个开着的输入面 face：`adjacent(position, face)` 处有导线，且
    //   `snapshot.permits(at, face ^ 1)`，就记一个 `Contact(receiver, at, snapshot.vertex(at))`，
    //   按 `snapshot.componentOf(at)` 分组；“preserving receiver order and then face order”。
    #[test]
    fn contacts_follow_receiver_then_face_order() {
        let mut registry = ConductorRegistry::new(100, 8).unwrap();
        // 一条线 x = 0..3（顶点 0..3），和远处单独的一格（顶点 4）。
        for x in 0..=3 {
            registry.put(p(x, 0, 0), 200).unwrap();
        }
        registry.put(p(10, 0, 0), 200).unwrap();
        // x = 2 的导线顶面关着。
        registry
            .put_with_faces(p(2, 0, 0), 200, ALL_FACES & !(1 << 1))
            .unwrap();
        let snapshot = registry.snapshot().unwrap();
        let receivers = [
            // 0：在 (1,1,0)，只从下面（面 0）输入 → 接 (1,0,0)。
            Endpoint::new(p(1, 1, 0), 1 << 0).unwrap(),
            // 1：在 (2,1,0)，从下面输入，但那根导线的顶面关着 → 没有接触点。
            Endpoint::new(p(2, 1, 0), 1 << 0).unwrap(),
            // 2：在 (4,0,0)，西面（面 4）接 (3,0,0)；六面都能输入。
            Endpoint::new(p(4, 0, 0), ALL_FACES).unwrap(),
            // 3：在 (0,1,0)，输入面是上面（面 1）：下面的导线不算。
            Endpoint::new(p(0, 1, 0), 1 << 1).unwrap(),
            // 4：在 (10,1,0)，接另一个分量。
            Endpoint::new(p(10, 1, 0), 1 << 0).unwrap(),
            // 5：和 0 在同一条线上的另一处，(3,0,1) 的北面（面 2）接 (3,0,0)。
            Endpoint::new(p(3, 0, 1), 1 << 2).unwrap(),
        ];
        let contacts = ReceiverContacts::new(&snapshot, &receivers).unwrap();
        let line = snapshot.component_of(p(0, 0, 0)).unwrap();
        let alone = snapshot.component_of(p(10, 0, 0)).unwrap();
        let wired: Vec<(u32, u32)> = contacts
            .in_component(line)
            .iter()
            .map(|contact| (contact.receiver, contact.vertex))
            .collect();
        assert_eq!(wired, [(0, line + 1), (2, line + 3), (5, line + 3)]);
        assert_eq!(contacts.in_component(alone).len(), 1);
        assert_eq!(contacts.in_component(alone)[0].position, p(10, 0, 0));
        assert_eq!(contacts.at(p(2, 1, 0)), [1]);
        assert!(contacts.at(p(9, 9, 9)).is_empty());
        assert!(contacts.in_component(999).is_empty());
        assert_eq!(Endpoint::new(p(0, 0, 0), 64), None);
    }

    // Java: Candidates.next()：“Merge direct and wired receiver IDs without changing registration order”：
    //   取直连和有线里序号较小的接收方；同一个接收方的多个接触点一起给出。
    #[test]
    fn candidates_merge_direct_and_wired_receivers() {
        let mut registry = ConductorRegistry::new(100, 8).unwrap();
        for x in 0..=2 {
            registry.put(p(x, 0, 0), 200).unwrap();
        }
        let snapshot = registry.snapshot().unwrap();
        let receivers = [
            // 0：在 (1,1,0)，下面接 (1,0,0)。
            Endpoint::new(p(1, 1, 0), 1 << 0).unwrap(),
            // 1：在 (5,5,5)，旁边没有导线；按这个位置查时它是直连。
            Endpoint::new(p(5, 5, 5), ALL_FACES).unwrap(),
            // 2：在 (1,0,1)，北面（面 2）接 (1,0,0)。
            Endpoint::new(p(1, 0, 1), ALL_FACES).unwrap(),
            // 3：在 (1,-1,0)，上面（面 1）接 (1,0,0)，东西两面没有导线。
            Endpoint::new(p(1, -1, 0), ALL_FACES).unwrap(),
        ];
        let contacts = ReceiverContacts::new(&snapshot, &receivers).unwrap();
        let line = snapshot.component_of(p(0, 0, 0)).unwrap();
        let mut candidates = contacts.candidates(p(5, 5, 5), line);
        assert!(candidates.has_wired_contacts());
        let mut seen = Vec::new();
        while candidates.advance() {
            seen.push((
                candidates.receiver(),
                candidates.direct(),
                candidates.contacts().len(),
            ));
        }
        assert_eq!(
            seen,
            [(0, false, 1), (1, true, 0), (2, false, 1), (3, false, 1)]
        );
        assert!(!candidates.advance());
        // 没有直连也没有有线：一个都没有。
        let mut none = contacts.candidates(p(9, 9, 9), 999);
        assert!(!none.has_wired_contacts() && !none.advance());
    }
}
