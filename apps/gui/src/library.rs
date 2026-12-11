//! Thin library invokables: each mirrors one `storey_ui::library` action.

use core::pin::Pin;

use cxx_qt_lib::QString;

use cxx_qt::Threading as _;

use crate::{
    store::{act, commit, ffi, take_state},
    support,
};

impl ffi::StoreyLibrary {
    pub(crate) fn set_filter(mut self: Pin<&mut Self>, query: QString) {
        let query = support::s(&query);
        act(self.as_mut(), move |st| {
            storey_ui::library::set_filter(st, query)
        });
    }

    pub(crate) fn toggle_untagged(mut self: Pin<&mut Self>) {
        act(self.as_mut(), storey_ui::library::toggle_untagged);
    }

    pub(crate) fn show_file_view(mut self: Pin<&mut Self>, file: bool) {
        act(self.as_mut(), move |st| {
            storey_ui::library::show_file_view(st, file)
        });
    }

    pub(crate) fn set_view_tags(mut self: Pin<&mut Self>, tags_json: QString) {
        // Materialization moves files: validate on the UI thread,
        // then run the flow on a worker under the busy flag.
        let raw = support::s(&tags_json);
        let tags = match storey_ui::library::parse_view_tags(&raw) {
            Ok(t) => t,
            Err(detail) => {
                act(self.as_mut(), move |st| {
                    storey_ui::support::fail(st, "view", &detail);
                });
                return;
            }
        };
        let mut st = take_state(self.as_mut());
        if st.claim_op("building view…") {
            commit(self.as_mut(), st);
            return;
        }
        let cwd = std::path::PathBuf::from(st.cwd.clone());
        commit(self.as_mut(), st);
        let thread = self.as_ref().qt_thread();
        std::thread::spawn(move || {
            let result = storey_ui::library::apply_view_tags_flow(&cwd, &tags);
            let _ = thread.queue(move |mut obj| {
                let mut st = take_state(obj.as_mut());
                st.finish_op();
                match result {
                    Ok(()) => {
                        st.status_text.clear();
                        storey_ui::state::sync_all(&mut st);
                    }
                    Err(detail) => storey_ui::support::fail(&mut st, "view", &detail),
                }
                commit(obj.as_mut(), st);
            });
        });
    }

    pub(crate) fn select_record(mut self: Pin<&mut Self>, id: QString) {
        let id = support::s(&id);
        act(self.as_mut(), move |st| {
            storey_ui::library::select_record(st, id)
        });
    }

    pub(crate) fn select_file(mut self: Pin<&mut Self>, path: QString) {
        let target = support::s(&path);
        act(self.as_mut(), move |st| {
            storey_ui::library::select_file(st, &target)
        });
    }
}
