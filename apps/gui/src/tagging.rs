//! Thin tag-editor invokables: each mirrors one `storey_ui::tagging` action.
//!
//! Suggest and metadata reads can run for seconds (plugin timeouts,
//! slow media headers): they execute on worker threads over
//! snapshots and apply their result back through the Qt queue,
//! claiming `busy` meanwhile — never blocking the UI thread.

use core::pin::Pin;

use cxx_qt::Threading as _;
use cxx_qt_lib::QString;

use crate::{
    store::{act, commit, ffi, take_state},
    support,
};

impl ffi::StoreyLibrary {
    pub(crate) fn apply_tags(mut self: Pin<&mut Self>, category: QString, values: QString) {
        let cat = support::s(&category);
        let vals = support::s(&values);
        act(self.as_mut(), move |st| {
            storey_ui::tagging::apply_tags(st, &cat, &vals)
        });
    }

    pub(crate) fn do_suggest(mut self: Pin<&mut Self>) {
        // Snapshot inputs, claim busy, then query plugins off-thread.
        let mut st = take_state(self.as_mut());
        if st.claim_op("suggesting…") {
            commit(self.as_mut(), st);
            return;
        }
        let record = st.records.iter().find(|r| r.id == st.selected_id).cloned();
        let Some(record) = record else {
            st.finish_op();
            st.status_text = "storey error: select a file first".into();
            commit(self.as_mut(), st);
            return;
        };
        let settings = st.settings.clone();
        let root = std::path::PathBuf::from(st.root.clone());
        commit(self.as_mut(), st);
        let thread = self.as_ref().qt_thread();
        std::thread::spawn(move || {
            let result = storey_ui::tagging::plugin_suggestions(&settings, &record, &root);
            let _ = thread.queue(move |mut obj| {
                let mut st = take_state(obj.as_mut());
                st.finish_op();
                match result {
                    Ok(list) if !list.is_empty() => {
                        st.suggestions_json = storey_ui::support::suggestions_json(&list);
                        st.suggestions = list;
                    }
                    Ok(_) => st.status_text = "no suggestions".into(),
                    Err(detail) => {
                        st.status_text = format!("all plugins failed: {detail}");
                    }
                }
                commit(obj.as_mut(), st);
            });
        });
    }

    pub(crate) fn read_metadata(mut self: Pin<&mut Self>) {
        let mut st = take_state(self.as_mut());
        if st.claim_op("reading metadata…") {
            commit(self.as_mut(), st);
            return;
        }
        let record = st.records.iter().find(|r| r.id == st.selected_id).cloned();
        let Some(record) = record else {
            st.finish_op();
            st.status_text = "storey error: select a file first".into();
            commit(self.as_mut(), st);
            return;
        };
        let root = std::path::PathBuf::from(st.root.clone());
        commit(self.as_mut(), st);
        let thread = self.as_ref().qt_thread();
        std::thread::spawn(move || {
            let list = storey_ui::tagging::metadata_suggestions(&record, &root);
            let _ = thread.queue(move |mut obj| {
                let mut st = take_state(obj.as_mut());
                st.finish_op();
                if list.is_empty() {
                    st.status_text = "no metadata found".into();
                } else {
                    st.suggestions_json = storey_ui::support::suggestions_json(&list);
                    st.suggestions = list;
                }
                commit(obj.as_mut(), st);
            });
        });
    }

    pub(crate) fn apply_suggestions(mut self: Pin<&mut Self>) {
        act(self.as_mut(), storey_ui::tagging::apply_suggestions);
    }
}
