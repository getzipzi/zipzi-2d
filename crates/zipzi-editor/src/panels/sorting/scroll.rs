use super::*;

#[derive(Clone)]
pub(super) enum ScrollTarget {
    Rows(UniformListScrollHandle, usize),
    Pixels(ScrollHandle),
}

impl ScrollTarget {
    fn interval(&self) -> Duration {
        Duration::from_millis(match self {
            Self::Rows(..) => 60,
            Self::Pixels(_) => 40,
        })
    }

    fn step(&self, direction: i32, cx: &App) {
        let row_height = crate::ui::compact::scaled(crate::ui::compact::ROW, cx);
        match self {
            Self::Rows(scroll, count) => {
                let top = (-scroll.0.borrow().base_handle.offset().y / row_height).floor() as usize;
                let index = (top as i32 + direction).clamp(0, count.saturating_sub(1) as i32);
                scroll.scroll_to_item_strict(index as usize, ScrollStrategy::Top);
            }
            Self::Pixels(scroll) => {
                let mut offset = scroll.offset();
                offset.y -= row_height * direction as f32;
                scroll.set_offset(offset);
            }
        }
    }

    fn bind<E: InteractiveElement>(self, list: E, state: &Entity<SortState>) -> E {
        let state = state.clone();
        list.on_drag_move(move |event: &DragMoveEvent<PaletteDrag>, window, cx| {
            let pointer = event.event.position;
            let edge = crate::ui::compact::scaled(crate::ui::compact::ROW, cx);
            let direction = if !event.bounds.contains(&pointer) {
                0
            } else if pointer.y < event.bounds.top() + edge {
                -1
            } else if pointer.y > event.bounds.bottom() - edge {
                1
            } else {
                0
            };
            state.update(cx, |state, cx| {
                state.scroll = (direction != 0).then(|| (self.clone(), direction));
                if direction != 0 && state.scroll_task.is_none() {
                    let mut interval = self.interval();
                    state.scroll_task = Some(cx.spawn_in(window, async move |this, cx| {
                        loop {
                            cx.background_executor().timer(interval).await;
                            let next = this
                                .update_in(cx, |state, window, cx| {
                                    if cx.has_active_drag()
                                        && state.active.is_some()
                                        && let Some((target, direction)) = &state.scroll
                                    {
                                        target.step(*direction, cx);
                                        window.refresh();
                                        return Some(target.interval());
                                    }
                                    state.scroll_task = None;
                                    None
                                })
                                .ok()
                                .flatten();
                            let Some(next) = next else { break };
                            interval = next;
                        }
                    }));
                }
            });
        })
    }
}

pub(in super::super) fn scroll_area(
    list: UniformList,
    state: &Entity<SortState>,
    scroll: &UniformListScrollHandle,
    count: usize,
) -> UniformList {
    ScrollTarget::Rows(scroll.clone(), count).bind(list, state)
}

pub(in super::super) fn scroll_div<E: StatefulInteractiveElement>(
    list: E,
    state: &Entity<SortState>,
    scroll: &ScrollHandle,
) -> E {
    ScrollTarget::Pixels(scroll.clone()).bind(list, state)
}
