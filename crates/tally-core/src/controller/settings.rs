//! Settings commands: the WIP cap and calendar preferences.

use crate::calendar_events::{CALENDAR_PREFS_KEY, CalendarPrefs};
use crate::error::DomainError;
use crate::ports::{EventKind, TaskSink};
use crate::time::Timestamp;
use crate::wip::{self, WipCap};

use super::{Change, Controller, entity_event};

impl<S: TaskSink> Controller<S> {
    pub(super) fn set_wip_cap(&mut self, value: u8, now: Timestamp) -> Result<Change, DomainError> {
        let cap = WipCap::new(value)?;
        let key = wip::settings_key();
        let event = entity_event(
            EventKind::SettingChanged,
            now,
            Some(serde_json::json!({ "key": key, "value": self.cap.get() })),
            Some(serde_json::json!({ "key": key, "value": cap.get() })),
        );
        self.sink.set_setting(key, &cap.get().to_string(), &event)?;
        self.cap = cap;
        self.cap_persisted = true;
        Ok(Change::WipCapSet(cap))
    }

    /// Persists the calendar preferences. They are not in the journal
    /// snapshot, so the command adds no undo entry.
    pub(super) fn set_calendar_prefs(
        &mut self,
        prefs: CalendarPrefs,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let stored = prefs.to_stored();
        let event = entity_event(
            EventKind::SettingChanged,
            now,
            Some(
                serde_json::json!({ "key": CALENDAR_PREFS_KEY, "value": self.calendar_prefs.to_stored() }),
            ),
            Some(serde_json::json!({ "key": CALENDAR_PREFS_KEY, "value": stored })),
        );
        self.sink.set_setting(CALENDAR_PREFS_KEY, &stored, &event)?;
        self.calendar_prefs = prefs;
        Ok(Change::CalendarPrefsSet)
    }
}
