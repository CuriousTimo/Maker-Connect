//! Part 6a of `docs/design/prusa-sdk-extension.md`: `SET_SERVER_INFO`, what the hub is and knows,
//! kept per device until its socket drops, and whether this agent fits it (ours, UI only).

use super::Agent;
use maker_connect_sdk::command::{Command, CommandHandler, Finish};
use maker_connect_sdk::consts::{self, Source};
use std::sync::Arc;

/// The last `SET_SERVER_INFO` a device was given.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ServerInfo {
    pub release: String,
    pub extensions: Vec<String>,
    pub wants: Vec<String>,
}

pub(crate) fn setup(agent: &Arc<Agent>, command: &Command) {
    let me = agent.clone();
    let h: CommandHandler = Arc::new(move |cmd| {
        let kwargs = cmd.kwargs().unwrap_or_default();
        *me.server.lock().unwrap() = Some(parse(&kwargs));
        Ok(Finish::new(Source::Connect))
    });
    command.set_handler(consts::Command::SetServerInfo, h);
}

fn parse(kwargs: &serde_json::Value) -> ServerInfo {
    let names = |key: &str| -> Vec<String> {
        kwargs[key]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|n| n.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    };
    ServerInfo {
        release: kwargs["release"].as_str().unwrap_or_default().to_owned(),
        extensions: names("extensions"),
        wants: names("wants"),
    }
}

/// What the device's card says: the hub's release and whether this device fits it, the issue's
/// short line then 6a's line per name; none told on this socket: 6a's "the server does not say
/// what it knows".
pub(crate) fn verdict(device: &[&str], server: Option<&ServerInfo>) -> Vec<String> {
    let Some(server) = server else {
        return vec!["the server does not say what it knows".to_owned()];
    };
    let lines = maker_connect_protocol::fit_lines(device, &server.extensions, &server.wants);
    let mut out = vec![format!("hub {}", server.release)];
    if lines.is_empty() {
        out.push("fits".to_owned());
    }
    out.extend(lines);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #54 on the agent: a hub inside the range, a hub this agent is newer or older than, and a
    /// hub that sent no SET_SERVER_INFO.
    #[test]
    fn the_agent_says_whether_it_fits_the_hub() {
        let me = ["type.string", "agent.id", "server.info", "label.page_size"];
        let hub = |extensions: &[&str], wants: &[&str]| {
            parse(&serde_json::json!({"release": "v0.3.0 · build 1a2b3c4",
                "extensions": extensions, "wants": wants}))
        };
        let inside = hub(&me, &["agent.id", "label.page_size"]);
        assert_eq!(
            verdict(&me, Some(&inside)),
            ["hub v0.3.0 · build 1a2b3c4", "fits"]
        );
        let older_hub = hub(&["type.string", "agent.id", "server.info"], &[]);
        assert_eq!(
            verdict(&me, Some(&older_hub))[1..],
            [
                "agent too new for this hub",
                "the server does not know `label.page_size`"
            ]
        );
        let newer_hub = hub(&me, &["label.page_size@2"]);
        assert_eq!(
            verdict(&me, Some(&newer_hub))[1..],
            [
                "agent too old",
                "the agent does not have `label.page_size@2`"
            ]
        );
        assert_eq!(
            verdict(&me, None),
            ["the server does not say what it knows"]
        );
    }
}
