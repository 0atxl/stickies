use adw::{glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

pub const REVEAL_MS: u32 = 160;
pub const COLLAPSE_MS: u32 = 110;
pub const PANEL_MS: u32 = 120;
pub const HOVER_MS: u32 = 120;
pub const HOVER_PAD: i32 = 4;

type TickRegistration = (
    gtk::TickCallbackId,
    glib::WeakRef<gtk::Widget>,
    glib::SignalHandlerId,
);

fn disconnect_unmap(registration: Option<TickRegistration>) {
    if let Some((_, widget, unmap)) = registration
        && let Some(widget) = widget.upgrade()
    {
        widget.disconnect(unmap);
    }
}

fn cancel_registration(registration: Option<TickRegistration>) {
    if let Some((tick, widget, unmap)) = registration {
        tick.remove();
        if let Some(widget) = widget.upgrade() {
            widget.disconnect(unmap);
        }
    }
}

pub struct FollowSlot {
    value: Cell<f64>,
    target: Cell<Option<f64>>,
}

impl FollowSlot {
    pub fn new(value: f64) -> Self {
        Self {
            value: Cell::new(value),
            target: Cell::new(None),
        }
    }
    pub fn value(&self) -> f64 {
        self.value.get()
    }
    #[cfg(test)]
    pub fn is_running(&self) -> bool {
        self.target.get().is_some()
    }
    pub fn jump(&self, value: f64) {
        self.target.set(None);
        self.value.set(value);
    }
}

struct FollowState {
    slots: RefCell<Vec<Rc<FollowSlot>>>,
    update: RefCell<Option<Rc<dyn Fn()>>>,
    tick: RefCell<Option<TickRegistration>>,
}

pub struct FollowDriver(Rc<FollowState>);

impl FollowDriver {
    pub fn new() -> Self {
        Self(Rc::new(FollowState {
            slots: RefCell::new(Vec::new()),
            update: RefCell::new(None),
            tick: RefCell::new(None),
        }))
    }
    pub fn cancel(&self) {
        cancel_registration(self.0.tick.borrow_mut().take());
        for slot in self.0.slots.borrow().iter() {
            slot.target.set(None);
        }
    }
    pub fn set_targets(
        &self,
        widget: &impl IsA<gtk::Widget>,
        slots: &[Rc<FollowSlot>],
        targets: &[f64],
        enabled: bool,
        update: impl Fn() + 'static,
    ) {
        if !enabled || !widget.is_mapped() {
            self.cancel();
            for (slot, &target) in slots.iter().zip(targets.iter()) {
                slot.jump(target);
            }
            update();
            return;
        }
        self.0.slots.replace(slots.to_vec());
        self.0.update.replace(Some(Rc::new(update)));
        let mut any_active = false;
        for (slot, &target) in slots.iter().zip(targets.iter()) {
            if slot.value.get() != target || slot.target.get().is_some() {
                slot.target.set(Some(target));
                any_active = true;
            }
        }
        if !any_active {
            if self.0.tick.borrow().is_some() {
                cancel_registration(self.0.tick.borrow_mut().take());
            }
            return;
        }
        if self.0.tick.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(&self.0);
        let unmap = widget.connect_unmap(move |_| {
            let Some(state) = weak.upgrade() else {
                return;
            };
            cancel_registration(state.tick.borrow_mut().take());
            let mut changed = false;
            for slot in state.slots.borrow().iter() {
                if let Some(target) = slot.target.take() {
                    slot.value.set(target);
                    changed = true;
                }
            }
            if changed && let Some(update) = state.update.borrow().clone() {
                update();
            }
        });
        let start_monotonic = glib::monotonic_time();
        let previous = Cell::new(None::<i64>);
        let weak = Rc::downgrade(&self.0);
        let tick = widget.add_tick_callback(move |_, clock| {
            let Some(state) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let now = clock.frame_time();
            let elapsed_us = match previous.replace(Some(now)) {
                None => {
                    if now > start_monotonic {
                        (now - start_monotonic).clamp(1_000, 50_000)
                    } else {
                        8_333
                    }
                }
                Some(prev) => (now - prev).clamp(0, 50_000),
            };
            // Frame-rate independent response: 99% of the distance in HOVER_MS.
            let remaining = (-(elapsed_us as f64 / 1_000.) * std::f64::consts::LN_10 * 2.
                / f64::from(HOVER_MS))
            .exp();
            let mut still_active = false;
            for slot in state.slots.borrow().iter() {
                let Some(target) = slot.target.get() else {
                    continue;
                };
                let value = target + (slot.value.get() - target) * remaining;
                let settled = (value - target).abs() < 0.001;
                slot.value.set(if settled { target } else { value });
                if settled {
                    slot.target.set(None);
                } else {
                    still_active = true;
                }
            }
            if !still_active {
                disconnect_unmap(state.tick.borrow_mut().take());
            }
            if let Some(update) = state.update.borrow().clone() {
                update();
            }
            if still_active {
                glib::ControlFlow::Continue
            } else {
                glib::ControlFlow::Break
            }
        });
        self.0
            .tick
            .replace(Some((tick, widget.as_ref().downgrade(), unmap)));
    }
}

impl Drop for FollowDriver {
    fn drop(&mut self) {
        self.cancel();
    }
}

struct Running {
    value: Cell<f64>,
    active: Cell<bool>,
    generation: Cell<u64>,
    start: RefCell<Option<TickRegistration>>,
}
pub struct Motion(Rc<Running>);

impl Running {
    fn cancel_start(&self) {
        cancel_registration(self.start.borrow_mut().take());
    }
}

impl Motion {
    pub fn new(value: f64) -> Self {
        Self(Rc::new(Running {
            value: Cell::new(value),
            active: Cell::new(false),
            generation: Cell::new(0),
            start: RefCell::new(None),
        }))
    }
    pub fn is_running(&self) -> bool {
        self.0.active.get()
    }
    pub fn value(&self) -> f64 {
        self.0.value.get()
    }
    pub fn cancel(&self) {
        self.0.active.set(false);
        self.0
            .generation
            .set(self.0.generation.get().wrapping_add(1));
        self.0.cancel_start();
    }
    pub fn jump(&self, value: f64) {
        self.cancel();
        self.0.value.set(value);
    }
    pub fn animate(
        &self,
        widget: &impl IsA<gtk::Widget>,
        to: f64,
        duration: u32,
        enabled: bool,
        update: impl Fn(f64) + 'static,
        done: impl Fn() + 'static,
    ) {
        self.cancel();
        let duration = if enabled { duration } else { 0 };
        let from = self.value();
        if duration == 0 || from == to || !widget.is_mapped() {
            self.0.value.set(to);
            update(to);
            done();
            return;
        }
        let generation = self.0.generation.get();
        update(from);
        if self.0.generation.get() != generation {
            return;
        }
        let update = Rc::new(update);
        let done = Rc::new(done);
        self.0.active.set(true);
        let call_monotonic = glib::monotonic_time();
        let start_time = Cell::new(None::<i64>);
        let initial_us = Cell::new(0i64);
        let weak = Rc::downgrade(&self.0);
        let unmap_update = update.clone();
        let unmap_done = done.clone();
        let unmap = widget.connect_unmap(move |_| {
            if let Some(running) = weak.upgrade()
                && running.generation.get() == generation
                && running.active.get()
            {
                running.active.set(false);
                running.cancel_start();
                running.value.set(to);
                unmap_update(to);
                if running.generation.get() == generation {
                    unmap_done();
                }
            }
        });
        let weak = Rc::downgrade(&self.0);
        let tick = widget.add_tick_callback(move |_, clock| {
            let Some(running) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if running.generation.get() != generation || !running.active.get() {
                return glib::ControlFlow::Break;
            }
            let now = clock.frame_time();
            let start = match start_time.get() {
                Some(start) => start,
                None => {
                    let init = if now > call_monotonic {
                        (now - call_monotonic).clamp(0, 16_667)
                    } else {
                        8_333
                    };
                    start_time.set(Some(now));
                    initial_us.set(init);
                    now
                }
            };
            let elapsed_us = (now - start).max(0) + initial_us.get();
            let t = (elapsed_us as f64 / (f64::from(duration) * 1_000.)).clamp(0., 1.);
            let eased = 1. - (1. - t).powi(3);
            let value = from + (to - from) * eased;
            running.value.set(if t >= 1. { to } else { value });
            update(running.value.get());
            if running.generation.get() != generation {
                return glib::ControlFlow::Break;
            }
            if t >= 1. {
                running.active.set(false);
                disconnect_unmap(running.start.borrow_mut().take());
                done();
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
        self.0
            .start
            .replace(Some((tick, widget.as_ref().downgrade(), unmap)));
    }
}
impl Drop for Motion {
    fn drop(&mut self) {
        self.cancel();
    }
}
