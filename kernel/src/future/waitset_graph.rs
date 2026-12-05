use alloc::vec::Vec;
use crate::handle::FutureHandle;
use super::waitset::{AttachError, ParentLink, WaitsetFuture, WaitsetTake, WAITSET_CHILD_CAPACITY};
use system::waitset::WaitEvent;

pub(crate) type ParentRow = Option<Vec<ParentLink>>;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(crate) enum SlotKind {
    Waitset,
    Leaf,
}

pub(crate) trait FutureSlots {
    fn is_live(&self, handle: FutureHandle) -> bool;
    fn is_completed(&self, handle: FutureHandle) -> Option<bool>;
    fn kind(&self, handle: FutureHandle) -> Option<SlotKind>;
    fn waitset_mut(&mut self, handle: FutureHandle) -> Option<&mut WaitsetFuture>;
    fn parents_mut(&mut self, handle: FutureHandle) -> Option<&mut ParentRow>;
}

pub(crate) fn is_waitset(slots: &impl FutureSlots, handle: FutureHandle) -> bool {
    matches!(slots.kind(handle), Some(SlotKind::Waitset))
}

pub(crate) fn attach(
    slots: &mut impl FutureSlots,
    set: FutureHandle,
    child: FutureHandle,
    tag: u32,
) -> Result<bool, AttachError> {
    let child_completed = match slots.kind(child) {
        None => return Err(AttachError::ChildInvalid),
        Some(SlotKind::Waitset) => return Err(AttachError::NestingForbidden),
        Some(SlotKind::Leaf) => matches!(slots.is_completed(child), Some(true)),
    };
    {
        let parent = match slots.waitset_mut(set) {
            Some(parent) => parent,
            None => return Err(AttachError::ParentNotFound),
        };
        if parent.has_child(child) {
            return Err(AttachError::ChildInvalid);
        }
        if parent.child_count() == WAITSET_CHILD_CAPACITY {
            return Err(AttachError::Full);
        }
        parent.add_child(child);
        if child_completed {
            parent.record(WaitEvent { child: child.pack() as u32, tag });
        }
    }
    if let Some(row) = slots.parents_mut(child) {
        row.get_or_insert_with(Vec::new).push(ParentLink { parent: set, tag });
    }
    Ok(child_completed)
}

pub(crate) fn detach(
    slots: &mut impl FutureSlots,
    set: FutureHandle,
    child: FutureHandle,
) -> Result<(), AttachError> {
    let edge_removed = match slots.waitset_mut(set) {
        Some(waitset) => waitset.remove_child(child),
        None => return Err(AttachError::ParentNotFound),
    };
    if !edge_removed {
        return Err(AttachError::ChildInvalid);
    }
    if let Some(row) = slots.parents_mut(child) {
        if let Some(links) = row {
            links.retain(|link| link.parent != set);
            if links.is_empty() {
                *row = None;
            }
        }
    }
    Ok(())
}

pub(crate) fn take_pending(slots: &mut impl FutureSlots, set: FutureHandle) -> WaitsetTake {
    loop {
        let event = match slots.waitset_mut(set) {
            Some(waitset) => match waitset.take_pending() {
                Some(event) => event,
                None => return WaitsetTake::Empty,
            },
            None => return WaitsetTake::Gone,
        };
        let live = match FutureHandle::from_packed(event.child as usize) {
            Some(child) => slots.is_live(child),
            None => false,
        };
        if live {
            return WaitsetTake::Event(event);
        }
    }
}

pub(crate) fn cascade(slots: &mut impl FutureSlots, completed: FutureHandle) -> Vec<FutureHandle> {
    let row = match slots.parents_mut(completed) {
        Some(row) => row.take().unwrap_or_default(),
        None => return Vec::new(),
    };
    let child_token = completed.pack() as u32;
    let mut kept = Vec::with_capacity(row.len());
    let mut awakened = Vec::new();
    for link in row {
        let recorded = match slots.waitset_mut(link.parent) {
            Some(waitset) => Some(waitset.record(WaitEvent { child: child_token, tag: link.tag })),
            None => None,
        };
        match recorded {
            None => continue,
            Some(became_signalled) => {
                if became_signalled {
                    awakened.push(link.parent);
                }
                kept.push(link);
            }
        }
    }
    if let Some(row) = slots.parents_mut(completed) {
        *row = if kept.is_empty() { None } else { Some(kept) };
    }
    awakened
}

pub(crate) fn unlink_child(slots: &mut impl FutureSlots, child: FutureHandle, row: Vec<ParentLink>) {
    for link in row {
        if let Some(waitset) = slots.waitset_mut(link.parent) {
            waitset.remove_child(child);
        }
    }
}

pub(crate) fn detach_all(slots: &mut impl FutureSlots, set: FutureHandle) -> bool {
    let Some(children) = slots.waitset_mut(set).map(|waitset| waitset.child_handles()) else {
        return false;
    };
    for child in children {
        let _ = detach(slots, set, child);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::future::Future;
    use crate::task::TaskHandle;
    use alloc::vec;

    const GHOST_OWNER: TaskHandle = TaskHandle::new(u16::MAX, 0);

    struct FakeSlot {
        waitset: Option<WaitsetFuture>,
        completed: bool,
        parents: ParentRow,
    }

    #[derive(Default)]
    struct FakeSlots {
        slots: Vec<Option<FakeSlot>>,
        next: u16,
    }

    impl FakeSlots {
        fn insert(&mut self, slot: FakeSlot) -> FutureHandle {
            let handle = FutureHandle::new(self.next, 0);
            self.next += 1;
            self.slots.push(Some(slot));
            handle
        }

        fn add_waitset(&mut self) -> FutureHandle {
            self.insert(FakeSlot { waitset: Some(WaitsetFuture::owned_by(GHOST_OWNER)), completed: false, parents: None })
        }

        fn add_leaf(&mut self) -> FutureHandle {
            self.insert(FakeSlot { waitset: None, completed: false, parents: None })
        }

        fn add_completed_leaf(&mut self) -> FutureHandle {
            self.insert(FakeSlot { waitset: None, completed: true, parents: None })
        }

        fn remove(&mut self, handle: FutureHandle) {
            self.slots[handle.index() as usize] = None;
        }

        fn parent_links(&self, handle: FutureHandle) -> usize {
            self.slots[handle.index() as usize]
                .as_ref()
                .and_then(|slot| slot.parents.as_ref().map(Vec::len))
                .unwrap_or(0)
        }

        fn child_count(&self, handle: FutureHandle) -> usize {
            self.slots[handle.index() as usize]
                .as_ref()
                .and_then(|slot| slot.waitset.as_ref())
                .map(WaitsetFuture::child_count)
                .unwrap_or(0)
        }
    }

    impl FutureSlots for FakeSlots {
        fn is_live(&self, handle: FutureHandle) -> bool {
            self.slots.get(handle.index() as usize).is_some_and(|slot| slot.is_some())
        }

        fn is_completed(&self, handle: FutureHandle) -> Option<bool> {
            let slot = self.slots.get(handle.index() as usize)?.as_ref()?;
            Some(slot.waitset.as_ref().map_or(slot.completed, |waitset| waitset.is_completed()))
        }

        fn kind(&self, handle: FutureHandle) -> Option<SlotKind> {
            let slot = self.slots.get(handle.index() as usize)?.as_ref()?;
            Some(if slot.waitset.is_some() { SlotKind::Waitset } else { SlotKind::Leaf })
        }

        fn waitset_mut(&mut self, handle: FutureHandle) -> Option<&mut WaitsetFuture> {
            self.slots.get_mut(handle.index() as usize)?.as_mut()?.waitset.as_mut()
        }

        fn parents_mut(&mut self, handle: FutureHandle) -> Option<&mut ParentRow> {
            self.slots.get_mut(handle.index() as usize)?.as_mut().map(|slot| &mut slot.parents)
        }
    }

    fn expect_event(take: WaitsetTake, expected_child: FutureHandle, expected_tag: u32) {
        match take {
            WaitsetTake::Event(event) => {
                assert_eq!(event.child, expected_child.pack() as u32);
                assert_eq!(event.tag, expected_tag);
            }
            WaitsetTake::Empty => panic!("expected recorded event, queue was empty"),
            WaitsetTake::Gone => panic!("expected recorded event, waitset was gone"),
        }
    }

    #[test]
    fn attach_rejects_absent_parent_and_leaves_child_row_untouched() {
        let mut slots = FakeSlots::default();
        let child = slots.add_leaf();
        assert_eq!(attach(&mut slots, FutureHandle::new(700, 9), child, 0), Err(AttachError::ParentNotFound));
        assert_eq!(slots.parent_links(child), 0);
    }

    #[test]
    fn attach_rejects_parent_that_is_not_a_waitset() {
        let mut slots = FakeSlots::default();
        let plain = slots.add_leaf();
        let child = slots.add_leaf();
        assert_eq!(attach(&mut slots, plain, child, 0), Err(AttachError::ParentNotFound));
        assert_eq!(slots.parent_links(child), 0);
    }

    #[test]
    fn attach_rejects_absent_child() {
        let mut slots = FakeSlots::default();
        let set = slots.add_waitset();
        assert_eq!(attach(&mut slots, set, FutureHandle::new(701, 9), 0), Err(AttachError::ChildInvalid));
        assert_eq!(slots.child_count(set), 0);
    }

    #[test]
    fn attach_rejects_waitset_child_and_self_attach() {
        let mut slots = FakeSlots::default();
        let set = slots.add_waitset();
        let other_set = slots.add_waitset();
        assert_eq!(attach(&mut slots, set, other_set, 0), Err(AttachError::NestingForbidden));
        assert_eq!(attach(&mut slots, set, set, 7), Err(AttachError::NestingForbidden));
        assert_eq!(slots.parent_links(other_set), 0);
        assert_eq!(slots.parent_links(set), 0);
    }

    #[test]
    fn attach_rejects_duplicate_child() {
        let mut slots = FakeSlots::default();
        let set = slots.add_waitset();
        let child = slots.add_leaf();
        assert_eq!(attach(&mut slots, set, child, 1), Ok(false));
        assert_eq!(attach(&mut slots, set, child, 2), Err(AttachError::ChildInvalid));
        assert_eq!(slots.parent_links(child), 1);
        assert_eq!(slots.child_count(set), 1);
    }

    #[test]
    fn attach_rejects_child_beyond_capacity() {
        let mut slots = FakeSlots::default();
        let set = slots.add_waitset();
        for _ in 0..WAITSET_CHILD_CAPACITY {
            let child = slots.add_leaf();
            assert_eq!(attach(&mut slots, set, child, 0), Ok(false));
        }
        let overflow = slots.add_leaf();
        assert_eq!(attach(&mut slots, set, overflow, 0), Err(AttachError::Full));
        assert_eq!(slots.parent_links(overflow), 0);
    }

    #[test]
    fn attach_latches_already_completed_child_and_reports_signalled() {
        let mut slots = FakeSlots::default();
        let set = slots.add_waitset();
        let done = slots.add_completed_leaf();
        assert_eq!(attach(&mut slots, set, done, 42), Ok(true));
        expect_event(take_pending(&mut slots, set), done, 42);
        assert!(matches!(take_pending(&mut slots, set), WaitsetTake::Empty));
    }

    #[test]
    fn attach_reports_not_signalled_for_a_pending_child() {
        let mut slots = FakeSlots::default();
        let set = slots.add_waitset();
        let child = slots.add_leaf();
        assert_eq!(attach(&mut slots, set, child, 1), Ok(false));
        assert!(matches!(take_pending(&mut slots, set), WaitsetTake::Empty));
    }

    #[test]
    fn is_waitset_distinguishes_waitsets_plain_slots_and_absent_handles() {
        let mut slots = FakeSlots::default();
        let set = slots.add_waitset();
        let plain = slots.add_leaf();
        assert!(is_waitset(&slots, set));
        assert!(!is_waitset(&slots, plain));
        assert!(!is_waitset(&slots, FutureHandle::new(703, 9)));
    }

    #[test]
    fn fan_in_records_into_every_attached_set_and_returns_both_parents() {
        let mut slots = FakeSlots::default();
        let first = slots.add_waitset();
        let second = slots.add_waitset();
        let child = slots.add_leaf();
        assert_eq!(attach(&mut slots, first, child, 1), Ok(false));
        assert_eq!(attach(&mut slots, second, child, 2), Ok(false));

        assert_eq!(cascade(&mut slots, child), vec![first, second]);

        expect_event(take_pending(&mut slots, first), child, 1);
        expect_event(take_pending(&mut slots, second), child, 2);
        assert!(matches!(take_pending(&mut slots, first), WaitsetTake::Empty));
    }

    #[test]
    fn cascade_prunes_links_to_dead_parents_without_recording() {
        let mut slots = FakeSlots::default();
        let set = slots.add_waitset();
        let child = slots.add_leaf();
        attach(&mut slots, set, child, 3).unwrap();
        slots.remove(set);

        assert_eq!(cascade(&mut slots, child), Vec::new());
        assert_eq!(slots.parent_links(child), 0);
    }

    #[test]
    fn cascade_keeps_links_to_live_parents_across_repeat_completions() {
        let mut slots = FakeSlots::default();
        let set = slots.add_waitset();
        let child = slots.add_leaf();
        attach(&mut slots, set, child, 4).unwrap();

        assert_eq!(cascade(&mut slots, child), vec![set]);
        assert_eq!(slots.parent_links(child), 1);
    }

    #[test]
    fn take_pending_drops_events_whose_child_is_dead() {
        let mut slots = FakeSlots::default();
        let set = slots.add_waitset();
        let child = slots.add_leaf();
        slots.remove(child);
        slots.waitset_mut(set).unwrap().record(WaitEvent { child: child.pack() as u32, tag: 5 });

        assert!(matches!(take_pending(&mut slots, set), WaitsetTake::Empty));
    }

    #[test]
    fn take_pending_on_non_waitset_or_absent_handle_is_gone() {
        let mut slots = FakeSlots::default();
        let plain = slots.add_leaf();
        assert!(matches!(take_pending(&mut slots, plain), WaitsetTake::Gone));
        assert!(matches!(take_pending(&mut slots, FutureHandle::new(702, 9)), WaitsetTake::Gone));
    }

    #[test]
    fn detach_purges_both_sides_and_allows_reattach() {
        let mut slots = FakeSlots::default();
        let set = slots.add_waitset();
        let child = slots.add_leaf();
        attach(&mut slots, set, child, 1).unwrap();

        assert_eq!(detach(&mut slots, set, child), Ok(()));
        assert_eq!(cascade(&mut slots, child), Vec::new());
        assert!(matches!(take_pending(&mut slots, set), WaitsetTake::Empty));
        assert_eq!(detach(&mut slots, set, child), Err(AttachError::ChildInvalid));

        assert_eq!(attach(&mut slots, set, child, 2), Ok(false));
        assert_eq!(slots.parent_links(child), 1);
        assert_eq!(cascade(&mut slots, child), vec![set]);
        expect_event(take_pending(&mut slots, set), child, 2);
    }

    #[test]
    fn detach_rejects_absent_and_non_waitset_parents() {
        let mut slots = FakeSlots::default();
        let plain = slots.add_leaf();
        let child = slots.add_leaf();
        assert_eq!(detach(&mut slots, plain, child), Err(AttachError::ParentNotFound));
        assert_eq!(detach(&mut slots, FutureHandle::new(704, 9), child), Err(AttachError::ParentNotFound));
    }

    #[test]
    fn detach_all_prunes_every_edge_and_reports_a_live_waitset() {
        let mut slots = FakeSlots::default();
        let set = slots.add_waitset();
        let first = slots.add_leaf();
        let second = slots.add_leaf();
        let plain = slots.add_leaf();
        attach(&mut slots, set, first, 1).unwrap();
        attach(&mut slots, set, second, 2).unwrap();

        assert!(detach_all(&mut slots, set));

        assert_eq!(slots.child_count(set), 0);
        assert_eq!(slots.parent_links(first), 0);
        assert_eq!(slots.parent_links(second), 0);
        assert!(!detach_all(&mut slots, plain));
        assert!(!detach_all(&mut slots, FutureHandle::new(705, 9)));
    }

    #[test]
    fn unlink_child_removes_the_edge_from_live_parents_only() {
        let mut slots = FakeSlots::default();
        let live_set = slots.add_waitset();
        let dead_set = slots.add_waitset();
        let child = slots.add_leaf();
        attach(&mut slots, live_set, child, 1).unwrap();
        attach(&mut slots, dead_set, child, 2).unwrap();
        let row = slots.parents_mut(child).unwrap().take().unwrap_or_default();
        slots.remove(dead_set);

        unlink_child(&mut slots, child, row);

        assert_eq!(slots.child_count(live_set), 0);
        assert_eq!(slots.child_count(dead_set), 0);
    }
}
