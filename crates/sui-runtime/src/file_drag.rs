//! Native drags have a window and a position but no captured SUI pointer.
use super::*;
use sui_core::FileDragEvent;

impl Runtime {
    /// Route a native file offer to the widget under the pointer. The result
    /// is the operation to report to the OS, including on the final drop.
    /// Imports accept Copy only. The source retains the original files.
    ///
    /// Send Enter once, Move for every change of position, and Drop or
    /// Leave to finish. Coordinates are logical window points, with origin
    /// at the top left of the client area. Stale events are ignored.
    pub fn dispatch_file_drag(
        &mut self,
        window_id: WindowId,
        event: FileDragEvent,
    ) -> Result<DropEffect> {
        let text = Arc::clone(&self.text_system);
        let fonts = Arc::clone(self.resources.fonts());
        let images = Arc::clone(self.resources.images());
        let window = self.window_mut(window_id)?;
        window.drain_reactive_invalidations();
        let effect = window.file_drag(event, text, fonts, images);
        window.drain_reactive_invalidations();
        Ok(effect)
    }

    /// Current effect after a layout or timer update, such as auto-scroll.
    pub fn file_drag_effect(&self, window_id: WindowId) -> Result<DropEffect> {
        Ok(self.window(window_id)?.external_drag_effect())
    }
}

impl ActiveDrag {
    pub(super) fn is_external(&self) -> bool {
        self.scope_id == DragScopeId::EXTERNAL_FILES
    }
}

impl WindowState {
    fn external_drag_effect(&self) -> DropEffect {
        self.active_drag
            .as_ref()
            .filter(|d| d.is_external())
            .map_or(DropEffect::None, |d| d.accepted_effect)
    }

    // A root that handles the grouped Enter already has the full offer.
    // Only older roots need the per-path window events. A handled hover
    // opts into drops outside more specific targets.
    pub(super) fn legacy_file_hover(
        &mut self,
        paths: &[std::path::PathBuf],
        effects: &mut EventEffects,
    ) {
        let mut fallback = DropEffect::None;
        for path in paths {
            let dispatch = self.dispatch_direct_event(
                self.root.id(),
                &Event::Window(WindowEvent::ExternalFileHovered(path.clone())),
            );
            if dispatch.handled {
                fallback = DropEffect::Copy;
            }
            effects.extend(dispatch);
        }
        if let Some(drag) = &mut self.active_drag {
            drag.legacy_file_hover = Some(fallback);
        }
    }

    fn file_drag(
        &mut self,
        event: FileDragEvent,
        text: Arc<TextSystem>,
        fonts: Arc<FontRegistry>,
        images: Arc<ImageRegistry>,
    ) -> DropEffect {
        let mut invalidations = Vec::new();
        let is_drop = matches!(event, FileDragEvent::Drop(_));
        let (position, paths) = match event {
            FileDragEvent::Enter { position, paths } => (Some(position), Some(paths)),
            FileDragEvent::Move(p) | FileDragEvent::Drop(p) => (Some(p), None),
            FileDragEvent::Leave => (None, None),
        };
        let position = position.filter(|p| p.x.is_finite() && p.y.is_finite());
        // A nested native loop must never complete or steal an in-app drag.
        if self.active_drag.as_ref().is_some_and(|d| !d.is_external()) {
            return DropEffect::None;
        }
        if (paths.is_some() || position.is_none())
            && let Some(drag) = &self.active_drag
        {
            let effects = self.finish_active_drag(drag.position, true);
            self.apply_event_effects(effects, &mut invalidations);
        }
        if let (Some(position), Some(paths)) = (position, paths)
            && !paths.is_empty()
        {
            self.active_drag = Some(ActiveDrag::from_request(BeginDragRequest {
                session_id: widget::next_drag_session_id(),
                scope_id: DragScopeId::EXTERNAL_FILES,
                pointer_id: 0,
                source: self.root.id(),
                position,
                payload: DragPayload::Files(paths.into()),
                allowed_effects: DropEffects::COPY,
                preview_label: None,
            }));
        }
        let mut result = DropEffect::None;
        if let Some(position) = position
            && let Some(drag) = &self.active_drag
        {
            let event = drag.event(DragEventKind::Over, position, None, DropEffect::None, None);
            self.ensure_graph_for_event(&event, text, fonts, images);
            self.apply_pending_overlay_focus(&mut invalidations);
            self.drag_targets_stale = false;
            let hit = self.pointer_hit_target(position);
            let effects = self.update_active_drag(position, hit);
            result = self.external_drag_effect();
            self.apply_event_effects(effects, &mut invalidations);
            if is_drop {
                let effects = self.finish_active_drag(position, false);
                self.apply_event_effects(effects, &mut invalidations);
            }
            self.record_event_invalidations(&invalidations, &event);
        }
        self.schedule.extend(&invalidations);
        self.pending_invalidations.extend(invalidations);
        self.refresh_cursor_icon();
        result
    }
}
