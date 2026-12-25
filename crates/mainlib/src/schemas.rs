//! JSON Schemas for the files in `/etc/mainlib/`, so text editors can suggest names and mark
//! mistakes. Those for dashboards and themes are beside their checks in `dashboards/`.

use serde_json::{Value, json};

use crate::{actions::for_dashboards, dashboards, defaults};

type Make = fn() -> Value;

/// Every kind of file that has a schema, for `mainlib schema KIND`.
pub const KINDS: [(&str, Make); 5] = [
    ("dashboard", dashboards::layout::schema),
    ("theme", dashboards::theme::schema),
    ("settings", settings),
    ("services", services),
    ("agents", agents),
];

fn file(title: &str, required: &[&str], properties: Value) -> Value {
    let mut properties = properties;
    properties["version"] = json!({ "const": 1 });
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": title, "type": "object", "properties": properties,
        "required": required, "additionalProperties": false,
    })
}

fn texts() -> Value {
    json!({ "type": "array", "items": { "type": "string" } })
}

/// `config.yaml`
pub fn settings() -> Value {
    let required = ["version", "listen", "allowed_users"];
    file(
        "Settings of the dashboard",
        &required,
        json!({
            "listen": { "type": "array", "minItems": 1, "items": { "type": "string" },
                "description": "Addresses to listen on, with a port of 1024 or higher" },
            "allowed_users": { "type": "array", "minItems": 1, "items": { "type": "string" },
                "description": "Linux users who may sign in" },
            "session_timeout_minutes": { "enum": defaults::SESSION_MINUTES_CHOICES,
                "default": defaults::SESSION_MINUTES,
                "description": "Minutes without activity before people are signed out" },
            "names": texts(),
            "terminal": { "type": "boolean", "default": true },
            "check_images": { "type": "boolean", "default": true },
        }),
    )
}

/// `services.yaml`
pub fn services() -> Value {
    let one = json!({
        "type": "object", "required": ["name"], "additionalProperties": false,
        "properties": {
            "name": { "type": "string" },
            "about": { "type": "string", "description": "One line under the name" },
            "icon": { "type": "string", "description": "One or two letters" },
            "container": { "type": "string", "description": "The container it runs in" },
            "service": { "type": "string", "description": "The systemd service it is" },
            "vm": { "type": "string", "description": "The virtual machine it runs in" },
            "web": { "type": ["integer", "string"],
                "description": "A port, a port with a path, or a whole address" },
            "hidden": { "type": "boolean", "description": "Leave this container out" },
        },
    });
    file(
        "Your services",
        &["version"],
        json!({ "services": { "type": ["array", "null"], "items": one } }),
    )
}

/// `agents.yaml`
pub fn agents() -> Value {
    let actions: Vec<_> = for_dashboards().map(|op| op.name).collect();
    let one = json!({
        "type": "object", "required": ["name", "user"], "additionalProperties": false,
        "properties": {
            "name": { "type": "string" },
            "user": { "type": "string", "description": "The person it works for" },
            "rights": { "enum": ["look", "ask", "change"], "default": "ask" },
            "may": { "type": "array", "items": { "enum": actions },
                "description": "Actions that do not wait for a person, with rights: change" },
        },
    });
    file(
        "Agents and their rights",
        &["version"],
        json!({ "agents": { "type": ["array", "null"], "items": one } }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        agents::parse as read_agents, config::Config, runs::launcher::parse as read_services,
    };

    /// The names in `schema`, each with a value that the program must accept.
    fn every_name(schema: &Value, values: Value) -> String {
        let names = |value: &Value| -> Vec<String> {
            let mut names: Vec<_> = value.as_object().unwrap().keys().cloned().collect();
            names.sort();
            names
        };
        assert_eq!(names(&schema["properties"]), names(&values));
        assert_eq!(schema["additionalProperties"], false);
        values.to_string()
    }

    #[test]
    fn schemas_name_what_the_program_reads() {
        let text = every_name(
            &settings(),
            json!({ "version": 1, "listen": ["127.0.0.1:8443"], "allowed_users": ["alex"],
                "session_timeout_minutes": 5, "names": ["dash"], "terminal": false, "check_images": false }),
        );
        assert_eq!(Config::parse(&text).unwrap().names, ["dash"]);
        assert_eq!(settings()["properties"]["names"]["type"], "array");

        let one = json!({ "name": "A", "about": "b", "icon": "c", "container": "d",
            "web": 80, "hidden": false });
        let mut all = one.clone();
        all["service"] = json!("e");
        all["vm"] = json!("f");
        let schema = services();
        every_name(&schema["properties"]["services"]["items"], all);
        let text = every_name(&schema, json!({ "version": 1, "services": [one] }));
        assert_eq!(read_services(&text).unwrap().len(), 1);

        let one = json!({ "name": "helper", "user": "alex", "rights": "change",
            "may": ["container.restart"] });
        let schema = agents();
        every_name(&schema["properties"]["agents"]["items"], one.clone());
        let text = every_name(&schema, json!({ "version": 1, "agents": [one] }));
        assert_eq!(read_agents(&text).unwrap().len(), 1);
    }
}
