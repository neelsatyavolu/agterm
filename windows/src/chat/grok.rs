//! Grok's `chat_history.jsonl` lines. They carry no times.

use super::read::Feed;
use super::{tools, Row};
use serde_json::Value;

pub fn line(feed: &mut Feed, line: &Value) {
    match line["type"].as_str() {
        // Your messages have a number; the rest is what Grok adds.
        Some("user") if line["prompt_index"].is_number() => {
            let text = tools::text(&line["content"]);
            let own = text.split_once("<user_query>").map_or(text.as_str(), |(_, rest)| rest.split("</user_query>").next().unwrap_or(rest));
            if !own.trim().is_empty() {
                feed.push(Row::User(own.trim().into()), None);
            }
        }
        Some("reasoning") => {
            let text = tools::text(&line["summary"]);
            if !text.trim().is_empty() {
                feed.push(Row::Thinking(text.trim().into()), None);
            }
        }
        Some("assistant") => {
            if let Some(text) = line["content"].as_str().map(str::trim).filter(|t| !t.is_empty()) {
                feed.push(Row::Reply(text.into()), None);
            }
            for call in line["tool_calls"].as_array().into_iter().flatten() {
                let input = call["arguments"].as_str().and_then(|a| serde_json::from_str(a).ok()).unwrap_or(Value::Null);
                let step = tools::step(call["name"].as_str().unwrap_or("Tool"), &input, &feed.cwd);
                feed.start(call["id"].as_str().unwrap_or(""), step, None);
            }
        }
        Some("tool_result") => {
            let output = tools::text(&line["content"]);
            feed.finish(line["tool_call_id"].as_str().unwrap_or(""), &output, output.starts_with("Error"), |_| {});
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::Status;
    use serde_json::json;

    #[test]
    fn reads_a_turn() {
        let mut feed = Feed::default();
        for l in [
            json!({"type": "user", "content": [{"type": "text", "text": "<user_info>"}]}),
            json!({"type": "user", "content": [{"type": "text", "text": "<user_query>\nhi\n</user_query>"}], "prompt_index": 0}),
            json!({"type": "assistant", "content": "Looking.", "tool_calls": [{"id": "c", "name": "list_dir", "arguments": "{\"target_directory\":\"/x\"}"}]}),
            json!({"type": "tool_result", "tool_call_id": "c", "content": "a\nb"}),
        ] {
            line(&mut feed, &l);
        }
        assert_eq!((feed.entries.len(), &feed.entries[0].row), (3, &Row::User("hi".into())));
        assert!(matches!(&feed.entries[2].row, Row::Step(s) if s.status == Status::Ok && s.subject == "/x" && s.output == "a\nb"));
    }
}
