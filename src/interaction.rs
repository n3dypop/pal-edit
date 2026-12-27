//! Short-lived gestures must never outlive their source selection.
use super::*;
use std::{cell::RefCell, rc::Rc};

#[derive(Clone)]
pub(super) struct PalTarget {
    generation: Arc<()>,
    player: usize,
    key: pal_edit::save::PalKey,
    slot: u32,
    mode: Mode,
    pub(super) id: usize,
}
impl PalTarget {
    pub(super) fn new(s: &Session, id: usize, mode: Mode) -> Self {
        let pal = &s.world.pals[id];
        Self {
            generation: s.generation.clone(),
            player: s.player,
            key: s.world.pal_key(pal),
            slot: pal.slot,
            mode,
            id,
        }
    }
    pub(super) fn current(&self, s: &Session, mode: Mode) -> bool {
        self.player == s.player
            && self.mode == mode
            && Arc::ptr_eq(&s.generation, &self.generation)
            && s.world
                .pals
                .get(self.id)
                .is_some_and(|p| p.slot == self.slot && s.world.pal_key(p) == self.key)
    }
}

#[derive(Default)]
pub(crate) struct Interaction {
    pub(super) jump: std::cell::Cell<Option<Cue>>,
    pub(super) preset_return: std::cell::Cell<Option<FocusHandle>>,
    pub(super) slider: Option<slider_ui::SliderDrag>,
    pub(super) destination: Option<(PalTarget, Option<Rc<BTreeSet<usize>>>)>,
    pub(super) evidence: Option<usize>,
    pub(super) picked_skill: Option<SkillDrag>,
    pub(super) drag: Rc<RefCell<Option<DragSource>>>,
    // All cards in this frame share one immutable multi-selection.
    pub(super) marked: Option<Rc<BTreeSet<usize>>>,
}

pub(super) enum DragSource {
    Pal(Box<pal_drag_ui::PalDragData>),
    Skill(Arc<SkillList>),
}
impl DragSource {
    fn current(&self, e: &Editor) -> bool {
        match self {
            Self::Pal(d) => d.current(e),
            Self::Skill(list) => {
                !e.busy
                    && matches!(e.panel, Panel::Roster)
                    && e.data.as_ref().is_some_and(|s| list.current(s, e.mode))
            }
        }
    }
}

impl Editor {
    pub(crate) fn cancel_interaction(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.interaction.destination = None;
        self.interaction.slider = None;
        self.interaction.picked_skill = None;
        self.interaction.drag.take();
        cx.stop_active_drag(window);
        cx.notify();
    }
    pub(super) fn sync_interaction(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.panel, Panel::Roster) {
            self.interaction.jump.set(None);
        }
        if !matches!(self.panel, Panel::Picker(..)) {
            self.interaction.evidence = None;
        }
        let marked = self.data.as_ref().filter(|s| s.multi).map(|s| &s.marked);
        if self.interaction.marked.as_deref() != marked {
            self.interaction.marked = marked.cloned().map(Rc::new);
        }
        if self
            .interaction
            .destination
            .as_ref()
            .is_some_and(|(p, selection)| {
                self.busy
                    || cx.has_active_drag()
                    || self.popup.open()
                    || self.menu.is_some()
                    || self.file_menu.is_some()
                    || !matches!(self.panel, Panel::Roster)
                    || selection.as_deref() != marked
                    || self.data.as_ref().is_none_or(|s| !p.current(s, self.mode))
            })
        {
            self.cancel_destination();
        }
        if self.interaction.picked_skill.as_ref().is_some_and(|drag| {
            self.busy
                || self.popup.open()
                || self.menu.is_some()
                || self.file_menu.is_some()
                || cx.has_active_drag()
                || !matches!(self.panel, Panel::Roster)
                || !self
                    .data
                    .as_ref()
                    .is_some_and(|s| !s.multi && drag.list.current(s, self.mode))
        }) {
            self.interaction.picked_skill = None;
        }
        if !cx.has_active_drag() {
            self.interaction.drag.take();
        } else if self
            .interaction
            .drag
            .borrow()
            .as_ref()
            .is_some_and(|d| !d.current(self))
        {
            self.interaction.drag.take();
            cx.stop_active_drag(window);
        }
        if self
            .interaction
            .slider
            .as_ref()
            .is_some_and(|d| !d.current(self))
        {
            self.interaction.slider = None;
        }
    }
}
