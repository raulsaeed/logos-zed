use std::{
    collections::HashMap,
    io::{self, BufRead, Read, Write},
};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

// ── LSP wire types ───────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
struct Request {
    jsonrpc: String,
    id: Option<Value>,
    method: String,
    params: Option<Value>,
}

#[derive(Debug, Serialize)]
struct Response {
    jsonrpc: String,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<Value>,
}

impl Response {
    fn ok(id: Value, result: Value) -> Self {
        Self { jsonrpc: "2.0".into(), id, result: Some(result), error: None }
    }
    fn null(id: Value) -> Self {
        Self { jsonrpc: "2.0".into(), id, result: Some(Value::Null), error: None }
    }
}

// ── Document store ───────────────────────────────────────────────────────────

#[derive(Default)]
struct Server {
    docs: HashMap<String, Vec<String>>,
}

impl Server {
    fn open(&mut self, uri: String, text: String) {
        self.docs.insert(uri, text.lines().map(String::from).collect());
    }

    fn change(&mut self, uri: String, text: String) {
        self.open(uri, text);
    }

    fn word_at(&self, uri: &str, line: usize, character: usize) -> Option<&str> {
        let lines = self.docs.get(uri)?;
        let text = lines.get(line)?;
        let chars: Vec<char> = text.chars().collect();
        if character > chars.len() {
            return None;
        }
        let start = (0..character)
            .rev()
            .find(|&i| !chars[i].is_alphanumeric() && chars[i] != '_')
            .map(|i| i + 1)
            .unwrap_or(0);
        let end = (character..chars.len())
            .find(|&i| !chars[i].is_alphanumeric() && chars[i] != '_')
            .unwrap_or(chars.len());
        if start >= end {
            return None;
        }
        Some(&text[start..end])
    }

    fn line_prefix(&self, uri: &str, line: usize, character: usize) -> Option<String> {
        let lines = self.docs.get(uri)?;
        let text = lines.get(line)?;
        Some(text.chars().take(character).collect())
    }
}

// ── Logos keyword data ───────────────────────────────────────────────────────

struct Keyword {
    label: &'static str,
    detail: &'static str,
    snippet: Option<&'static str>,
    kind: u32, // LSP CompletionItemKind
    doc: &'static str,
}

fn keywords() -> Vec<Keyword> {
    vec![
        Keyword {
            label: "ctor",
            detail: "Constructor",
            snippet: Some("ctor {\n\t$1\n}"),
            kind: 3, // Constructor
            doc: "#### Logos Constructor\n```\n%ctor {\n\t/* body */\n}\n```\nGenerate an anonymous constructor (of default priority).\nThis function is executed after the binary is loaded into memory.\n`argc`, `argv`, and `envp` are implicit arguments so they can be used as they would be in a `main` function.",
        },
        Keyword {
            label: "dtor",
            detail: "Deconstructor",
            snippet: Some("dtor {\n\t$1\n}"),
            kind: 3,
            doc: "#### Logos Deconstructor\n```\n%dtor {\n\t/* body */\n}\n```\nGenerate an anonymous deconstructor (of default priority).\nThis function is executed before the binary is unloaded from memory.\n`argc`, `argv`, and `envp` are implicit arguments so they can be used as they would be in a `main` function.",
        },
        Keyword {
            label: "group GroupName",
            detail: "Group",
            snippet: Some("group ${1:GroupName}\n$0\n%end"),
            kind: 3,
            doc: "#### Logos Group\n```\n%group GroupName\n/* %hooks */\n%end\n```\nGenerate a hook group with the name `GroupName`.\nGroups can be used for conditional initialization or code organization.\nAll ungrouped hooks are in the default group, initializable via `%init` without arguments.\nCannot be inside another `%group` block.",
        },
        Keyword {
            label: "hook HookName",
            detail: "Hook",
            snippet: Some("hook ${1:HookName}\n$0\n%end"),
            kind: 3,
            doc: "### Logos Hook\n```\n%hook ClassName\n/* objc methods */\n%end\n```\nOpen a hook block for the class named `ClassName`.\nCan be inside a `%group` block.\n\n**Example**:\n```\n%hook SBApplicationController\n- (void)uninstallApplication:(SBApplication *)application {\n\tNSLog(@\"Hey, we're hooking uninstallApplication:!\");\n\t%orig;\n}\n%end\n```",
        },
        Keyword {
            label: "new",
            detail: "New",
            snippet: Some("new\n${1}"),
            kind: 2, // Method
            doc: "#### Logos New Method\n```\n%new\n/* objc method */\n```\nAdd a new method to a hooked class or subclass.\nMust be inside a `%hook` or `%subclass` block.",
        },
        Keyword {
            label: "new(signature)",
            detail: "New (Signature)",
            snippet: Some("new(${1:signature})\n$0"),
            kind: 2,
            doc: "#### Logos New Method\n```\n%new(signature)\n/* objc method */\n```\nAdd a new method with an explicit type encoding.\nMust be inside a `%hook` or `%subclass` block.",
        },
        Keyword {
            label: "subclass ClassName : SuperClass",
            detail: "Subclass",
            snippet: Some("subclass ${1:ClassName} : ${2:SuperClass}\n$0\n%end"),
            kind: 8, // Interface
            doc: "#### Logos Subclass\n```\n%subclass ClassName: Superclass <Protocol list>\n/* %properties and methods */\n%end\n```\nGenerate a subclass at runtime.\nUse `%property` to add properties and `%new` for methods not in the superclass.\nTo instantiate, use the `%c` operator.",
        },
        Keyword {
            label: "property (attributes...) Type name",
            detail: "Property",
            snippet: Some("property (${1:attributes...}) ${2:Type} ${0:name}"),
            kind: 10, // Property
            doc: "#### Logos Property\n```\n%property (nonatomic|assign|retain|copy|weak|strong|getter=...|setter=...) Type name;\n```\nAdd a property to a `%subclass` or existing class within `%hook`.\nMust be inside a `%hook` or `%subclass` block.",
        },
        Keyword {
            label: "end",
            detail: "End Directive",
            snippet: None,
            kind: 14, // Keyword
            doc: "#### Logos End Directive\n```\n%end\n```\nClose a `%group`, `%hook` or `%subclass` block.",
        },
        Keyword {
            label: "init",
            detail: "Init",
            snippet: None,
            kind: 24, // Operator
            doc: "#### Logos Init\n```\n%init;\n```\nInitialize a group's method and function hooks.\nPassing no group name initializes the default group.",
        },
        Keyword {
            label: "init([...])",
            detail: "Init (Arguments)",
            snippet: Some("init([${1:ClassName}=${2:expr}, ${0:...}]);"),
            kind: 24,
            doc: "#### Logos Init\n```\n%init([<ClassName>=<expr>, …]);\n```\nInitialize a group's hooks, substituting class expressions at runtime.",
        },
        Keyword {
            label: "init([[+|-], ...])",
            detail: "Init (Group + Arguments)",
            snippet: Some("init(${1:GroupName}[, [${2:+|-}]${3:ClassName}=${4:expr}, ${0:...}]);"),
            kind: 24,
            doc: "#### Logos Init\n```\n%init(GroupName[, [+|-]<ClassName>=<expr>, …]);\n```\nInitialize a named group's hooks, with optional class substitutions.",
        },
        Keyword {
            label: "c()",
            detail: "Class",
            snippet: Some("c(${1:ClassName})"),
            kind: 24,
            doc: "#### Logos Class\n```\n%c([+|-]ClassName)\n```\nEvaluates to `ClassName` at runtime.\nIf the `+` sigil is specified, it evaluates to MetaClass instead of Class.",
        },
        Keyword {
            label: "orig",
            detail: "Orig",
            snippet: None,
            kind: 24,
            doc: "#### Logos Orig\n```\n%orig\n```\nCall the original hooked function or method.\nDoesn't work in a `%new`'d method.",
        },
        Keyword {
            label: "orig()",
            detail: "Orig (Arguments)",
            snippet: Some("orig(${1:args...})"),
            kind: 24,
            doc: "#### Logos Orig\n```\n%orig(args, …)\n```\nCall the original hooked function with explicit arguments.\n`self` and `_cmd` are provided automatically.",
        },
        Keyword {
            label: "log",
            detail: "Log",
            snippet: None,
            kind: 24,
            doc: "#### Logos Log\n```\n%log;\n```\nDump the method arguments to syslog.",
        },
        Keyword {
            label: "log()",
            detail: "Log (Arguments)",
            snippet: Some("log(${1:args...})"),
            kind: 24,
            doc: "#### Logos Log\n```\n%log([(<type>)<expr>, …]);\n```\nDump method arguments and typed expressions to syslog.",
        },
    ]
}

fn hover_doc(word: &str) -> Option<&'static str> {
    // Match by the first word of the label (e.g. "hook HookName" -> "hook")
    keywords()
        .into_iter()
        .find(|kw| kw.label.split_whitespace().next().unwrap_or(kw.label) == word)
        .map(|kw| kw.doc)
}

// ── LSP request handlers ─────────────────────────────────────────────────────

fn handle_initialize() -> Value {
    json!({
        "capabilities": {
            "textDocumentSync": {
                "openClose": true,
                "change": 1  // Full sync
            },
            "completionProvider": {
                "triggerCharacters": ["%"],
                "resolveProvider": false
            },
            "hoverProvider": true
        },
        "serverInfo": {
            "name": "logos-lsp",
            "version": "0.1.0"
        }
    })
}

fn handle_completion(server: &Server, params: &Value) -> Value {
    let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
    let line = params["position"]["line"].as_u64().unwrap_or(0) as usize;
    let character = params["position"]["character"].as_u64().unwrap_or(0) as usize;

    // Only trigger when the line starts with %
    let prefix = server.line_prefix(uri, line, character).unwrap_or_default();
    if !prefix.trim_start().starts_with('%') {
        return json!(null);
    }

    let items: Vec<Value> = keywords()
        .into_iter()
        .map(|kw| {
            let mut item = json!({
                "label": format!("%{}", kw.label),
                "kind": kw.kind,
                "detail": kw.detail,
                "documentation": {
                    "kind": "markdown",
                    "value": kw.doc
                }
            });
            if let Some(snippet) = kw.snippet {
                item["insertTextFormat"] = json!(2); // Snippet
                item["insertText"] = json!(snippet);
            } else {
                item["insertText"] = json!(kw.label.split_whitespace().next().unwrap_or(kw.label));
            }
            item
        })
        .collect();

    json!({ "isIncomplete": false, "items": items })
}

fn handle_hover(server: &Server, params: &Value) -> Value {
    let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
    let line = params["position"]["line"].as_u64().unwrap_or(0) as usize;
    let character = params["position"]["character"].as_u64().unwrap_or(0) as usize;

    let word = match server.word_at(uri, line, character) {
        Some(w) => w.to_string(),
        None => return Value::Null,
    };

    match hover_doc(&word) {
        Some(doc) => json!({
            "contents": {
                "kind": "markdown",
                "value": doc
            }
        }),
        None => Value::Null,
    }
}

// ── I/O loop ─────────────────────────────────────────────────────────────────

fn read_message(stdin: &io::Stdin) -> Option<Vec<u8>> {
    let mut content_length: Option<usize> = None;
    let mut line = String::new();

    loop {
        line.clear();
        stdin.lock().read_line(&mut line).ok()?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
            content_length = rest.trim().parse().ok();
        }
    }

    let len = content_length?;
    let mut body = vec![0u8; len];
    stdin.lock().read_exact(&mut body).ok()?;
    Some(body)
}

fn send_message(stdout: &mut impl Write, value: &Value) {
    let body = serde_json::to_string(value).expect("serialization failed");
    write!(stdout, "Content-Length: {}\r\n\r\n{}", body.len(), body)
        .expect("write failed");
    stdout.flush().expect("flush failed");
}

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut stdout = stdout.lock();
    let mut server = Server::default();

    loop {
        let body = match read_message(&stdin) {
            Some(b) => b,
            None => break,
        };

        let request: Request = match serde_json::from_slice(&body) {
            Ok(r) => r,
            Err(_) => continue,
        };

        let id = request.id.unwrap_or(Value::Null);
        let params = request.params.unwrap_or(Value::Null);

        match request.method.as_str() {
            "initialize" => {
                let resp = Response::ok(id, handle_initialize());
                send_message(&mut stdout, &json!(resp));
            }
            "initialized" => {} // notification, no response
            "shutdown" => {
                let resp = Response::null(id);
                send_message(&mut stdout, &json!(resp));
            }
            "exit" => std::process::exit(0),

            "textDocument/didOpen" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("").to_string();
                let text = params["textDocument"]["text"].as_str().unwrap_or("").to_string();
                server.open(uri, text);
            }
            "textDocument/didChange" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("").to_string();
                if let Some(changes) = params["contentChanges"].as_array() {
                    if let Some(change) = changes.last() {
                        let text = change["text"].as_str().unwrap_or("").to_string();
                        server.change(uri, text);
                    }
                }
            }
            "textDocument/didClose" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
                server.docs.remove(uri);
            }

            "textDocument/completion" => {
                let result = handle_completion(&server, &params);
                let resp = Response::ok(id, result);
                send_message(&mut stdout, &json!(resp));
            }
            "textDocument/hover" => {
                let result = handle_hover(&server, &params);
                let resp = if result.is_null() {
                    Response::null(id)
                } else {
                    Response::ok(id, result)
                };
                send_message(&mut stdout, &json!(resp));
            }

            _ => {} // ignore unknown methods
        }
    }
}
