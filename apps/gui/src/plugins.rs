//! Thin plugin-dialog invokables: each mirrors one `ui` state action.
//!
//! Git installs clone over the network: they run on a worker thread
//! over a settings snapshot and apply back through the Qt queue.

use core::pin::Pin;

use cxx_qt::Threading as _;
use cxx_qt_lib::QString;

use crate::{
    store::{act, commit, ffi, take_state},
    support,
};

impl ffi::StoreyLibrary {
    pub(crate) fn reload_plugins(mut self: Pin<&mut Self>) {
        act(self.as_mut(), storey_ui::state::State::reload_plugins);
    }

    pub(crate) fn set_plugin_enabled(mut self: Pin<&mut Self>, index: i32, enabled: bool) {
        act(self.as_mut(), move |st| {
            st.set_plugin_enabled(index as usize, enabled)
        });
    }

    pub(crate) fn add_plugin(mut self: Pin<&mut Self>, url: QString) {
        let url = support::s(&url);
        let mut st = take_state(self.as_mut());
        if st.claim_op("installing plugin…") {
            commit(self.as_mut(), st);
            return;
        }
        let mut settings = st.settings.clone();
        commit(self.as_mut(), st);
        let thread = self.as_ref().qt_thread();
        std::thread::spawn(move || {
            let result = storey_ui::plugins::install_plugin(&mut settings, &url)
                .map(|name| (settings, name));
            let _ = thread.queue(move |mut obj| {
                let mut st = take_state(obj.as_mut());
                st.finish_op();
                match result {
                    Ok((settings, name)) => {
                        st.settings = settings;
                        st.reload_plugins();
                        st.status_text =
                            format!("plugin {name} installed (disabled — enable it to use)");
                    }
                    Err(detail) => {
                        st.status_text = format!("storey error: {detail}");
                    }
                }
                commit(obj.as_mut(), st);
            });
        });
    }
}
