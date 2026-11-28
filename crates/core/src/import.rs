//! Local import of a user-provided official ChatGPT conversations.json.
//! Imports visible text in the selected branch, not attachment bytes or alternate branches.
use crate::Message;
use serde_json::Value;
use std::collections::HashSet;

pub struct ArchivedChat {
    pub source_id: String,
    pub title: String,
    pub messages: Vec<Message>,
}

pub fn parse(json: &str) -> Result<Vec<ArchivedChat>, String> {
    let root: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let array = root.as_array().ok_or("Expected conversations.json array")?;
    let mut result = Vec::new();
    for chat in array {
        let id = chat["id"]
            .as_str()
            .or_else(|| chat["conversation_id"].as_str())
            .ok_or("Missing conversation ID")?;
        let map = chat["mapping"].as_object().ok_or("Missing mapping")?;
        let mut cursor = chat["current_node"].as_str();
        let mut visited = HashSet::new();
        let mut messages = Vec::new();
        while let Some(key) = cursor {
            if !visited.insert(key) {
                return Err("Invalid cycle in conversation".into());
            }
            let node = map.get(key).ok_or("Missing branch node")?;
            let msg = &node["message"];
            let role = msg["author"]["role"].as_str().unwrap_or("");
            let hidden = msg["metadata"]["is_visually_hidden_from_conversation"]
                .as_bool()
                .unwrap_or(false);
            if !hidden && (role == "user" || role == "assistant") {
                let parts = msg["content"]["parts"].as_array();
                let text = parts
                    .map(|p| {
                        p.iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default();
                if !text.is_empty() {
                    messages.push(Message {
                        role: role.into(),
                        content: text,
                        attachments: Vec::new(),
                    })
                }
            }
            cursor = node["parent"].as_str();
        }
        messages.reverse();
        result.push(ArchivedChat {
            source_id: id.into(),
            title: chat["title"].as_str().unwrap_or("Без названия").into(),
            messages,
        });
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use crate::Store;
    #[test]
    fn imports_visible_branch_once_per_account() {
        let mut s = Store::open(":memory:").unwrap();
        let fixture = r#"[{"id":"1","title":"Archive","current_node":"b","mapping":{"a":{"parent":null,"message":{"author":{"role":"user"},"content":{"parts":["hello"]}}},"b":{"parent":"a","message":{"author":{"role":"assistant"},"content":{"parts":["world"]}}},"c":{"parent":"a","message":{"author":{"role":"assistant"},"content":{"parts":["other"]}}}}}]"#;
        assert_eq!(s.import_archive(fixture, "home").unwrap(), 1);
        assert_eq!(s.import_archive(fixture, "home").unwrap(), 0);
        assert_eq!(s.import_archive(fixture, "work").unwrap(), 1);
        let chats = s.chats("").unwrap();
        assert!(chats.iter().all(|c| c.archive));
        assert_eq!(s.messages(chats[0].id).unwrap()[1].content, "world");
        assert!(s.chats("other").unwrap().is_empty());
        assert!(s.import_archive("{}", "home").is_err());
        assert_eq!(s.chats("").unwrap().len(), 2);
    }
}
