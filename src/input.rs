// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: Apache-2.0

//! The rule input: a normalized model of a Yoke document that every
//! adapter builds and every rule reads.
//!
//! Rules never look at raw JSON shapes; they read a [`RuleInput`], so one
//! rule implementation serves every source a document can come from. The
//! adapter of record is [`from_compiled`], over the compiled document the
//! language emits (the same shape the FastYoke server stores as a
//! `YokeDoc`); [`from_schema_json`] builds the same model from one bare FSM
//! schema in any of its historical dialects. Source spans and the tenant's
//! [`Tier`] are not in either JSON shape, so they are the caller's to add.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

/// The tenant's tier, for the grant gate. Ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    /// The free tier.
    Hobby,
    /// Starter.
    Starter,
    /// Pro: scripting.
    Pro,
    /// Team: data grants, advanced app builder.
    Team,
    /// Enterprise.
    Enterprise,
    /// Fleet.
    Fleet,
}

impl Tier {
    /// A tier from its name, case-insensitively.
    #[must_use]
    pub fn parse(name: &str) -> Option<Tier> {
        match name.to_ascii_lowercase().as_str() {
            "hobby" | "free" => Some(Tier::Hobby),
            "starter" | "solo" => Some(Tier::Starter),
            "pro" => Some(Tier::Pro),
            "team" => Some(Tier::Team),
            "enterprise" => Some(Tier::Enterprise),
            "fleet" => Some(Tier::Fleet),
            _ => None,
        }
    }
}

/// Document metadata.
#[derive(Debug, Clone, Default)]
pub struct Meta {
    /// `meta.slug`.
    pub slug: String,
    /// `meta.name`.
    pub name: String,
    /// `meta.tagline`.
    pub tagline: String,
    /// `meta.spec_version`, `"1.0"` when absent.
    pub spec_version: String,
    /// `meta.classification`.
    pub classification: String,
    /// Whether an `engine` manifest is present.
    pub engine: bool,
}

/// One state of a board.
#[derive(Debug, Clone, Default)]
pub struct State {
    /// The name.
    pub name: String,
    /// `is_initial`.
    pub initial: bool,
    /// Declared in `terminal_states`.
    pub terminal: bool,
    /// The `sla` block of a schema-dialect state, verbatim.
    pub sla: Option<Value>,
    /// The JSON pointer of this state in the linted input:
    /// `/boards/<b>/states/<i>` in a compiled document, `/states/<i>` in a
    /// bare schema whose `states` is an array, and `/states/<name>`
    /// (escaped per RFC 6901) when `states` is an object keyed by name.
    pub path: String,
}

/// One transition of a board.
#[derive(Debug, Clone, Default)]
pub struct Transition {
    /// The event.
    pub event: String,
    /// The source state.
    pub from: String,
    /// The target state.
    pub to: String,
    /// The guard, verbatim (tagged `kind` in the compiled form; bare
    /// `JSONLogic` in a schema).
    pub guard: Option<Value>,
    /// The actions, groups flattened, each `{ action_type, payload_template }`.
    pub actions: Vec<Value>,
    /// The index in the board's `transitions`.
    pub index: usize,
    /// The edge is marked `aside`.
    pub aside: bool,
    /// This event's key atoms. Empty means the board clause applies.
    pub idempotency: Vec<String>,
    /// The `fail` state. Empty when the transition does not name one.
    pub fail_state: Option<String>,
    /// The `by` roles. Empty when the transition names no actor.
    pub actors: Vec<String>,
}

/// One board.
#[derive(Debug, Clone, Default)]
pub struct Board {
    /// The entity.
    pub entity: String,
    /// `(singular, plural)` display labels.
    pub ui_aliases: Option<(String, String)>,
    /// The states.
    pub states: Vec<State>,
    /// The transitions.
    pub transitions: Vec<Transition>,
    /// The guarantee spine. Empty when the workflow does not name one.
    pub guarantee: Vec<String>,
    /// The workflow key atoms. Empty when the workflow does not name one.
    pub idempotency: Vec<String>,
    /// `enforce actors`: the `by` lists are enforced.
    pub enforce_actors: bool,
    /// The index in `boards`.
    pub index: usize,
    /// The JSON pointer of this board in the linted input: `/boards/<index>`
    /// in a compiled document, and empty for a bare schema, which is the
    /// board itself. Every finding path on the board starts with it.
    pub pointer: String,
}

impl Board {
    /// The initial state's name.
    #[must_use]
    pub fn initial(&self) -> Option<&str> {
        self.states
            .iter()
            .find(|s| s.initial)
            .map(|s| s.name.as_str())
    }

    /// The state names.
    #[must_use]
    pub fn state_names(&self) -> Vec<String> {
        self.states.iter().map(|s| s.name.clone()).collect()
    }

    /// The `(from, to)` edges.
    #[must_use]
    pub fn edges(&self) -> Vec<(String, String)> {
        self.transitions
            .iter()
            .map(|t| (t.from.clone(), t.to.clone()))
            .collect()
    }

    /// The JSON pointer of this board in the linted input (see
    /// [`Board::pointer`]); empty for a bare schema.
    #[must_use]
    pub fn path(&self) -> String {
        self.pointer.clone()
    }
}

/// One block, top-level or nested in a container.
#[derive(Debug, Clone, Default)]
pub struct Block {
    /// The compiled id.
    pub id: Option<String>,
    /// The `type`.
    pub block_type: String,
    /// The `config`, verbatim.
    pub config: Value,
    /// The JSON pointer of the block.
    pub path: String,
}

/// One page.
#[derive(Debug, Clone, Default)]
pub struct Page {
    /// The slug.
    pub slug: String,
    /// `list_page`, `detail_template` or `custom`.
    pub kind: String,
    /// The bound entity.
    pub entity_name: Option<String>,
    /// Whether `ext_id` is present.
    pub has_ext_id: bool,
    /// Whether `ext_page_path` is present.
    pub has_ext_page_path: bool,
    /// An `spa` page's directory: the folder whose `index.tsx` is the
    /// page's entry point. `None` for every other page kind.
    pub spa_dir: Option<String>,
    /// An `spa` page's `sdk:`-prefixed grant.
    pub grant: Vec<String>,
    /// The paths of an `spa` page's inlined sources; empty until a tool
    /// inlines the directory.
    pub spa_files: Vec<String>,
    /// The blocks, nested ones included.
    pub blocks: Vec<Block>,
    /// The index in `pages`.
    pub index: usize,
}

impl Page {
    /// The JSON pointer of this page.
    #[must_use]
    pub fn path(&self) -> String {
        format!("/pages/{}", self.index)
    }
}

/// One declared field.
#[derive(Debug, Clone, Default)]
pub struct Field {
    /// The key.
    pub key: String,
    /// The type name.
    pub field_type: String,
    /// The target of a relationship field.
    pub entity: Option<String>,
    /// `is_pii`.
    pub is_pii: bool,
    /// Roles who may see a masked field in the clear. Empty when the field
    /// names no `mask except`.
    pub mask_except: Vec<String>,
    /// The currency of a money field.
    pub currency: Option<String>,
    /// Options of an `enum` field.
    pub options: Vec<String>,
}

/// One declared entity.
#[derive(Debug, Clone, Default)]
pub struct Entity {
    /// The name.
    pub name: String,
    /// `ledger`, `rollup` or `None`.
    pub kind: Option<String>,
    /// The fields.
    pub fields: Vec<Field>,
    /// `edge` or `replicated`, when the entity names a device copy.
    pub place: Option<String>,
    /// `lww`, `fsm`, or `reject`.
    pub conflict: Option<String>,
    /// The index in `entities`.
    pub index: usize,
}

/// The seed.
#[derive(Debug, Clone, Default)]
pub struct Seed {
    /// Rows per entity, verbatim.
    pub rows: BTreeMap<String, Vec<Value>>,
    /// Jobs, verbatim.
    pub jobs: Vec<Value>,
    /// `demo` or `starter`.
    pub class: Option<String>,
    /// The listing the seed requires.
    pub depends_on: Option<String>,
}

/// One primitive binding.
#[derive(Debug, Clone, Default)]
pub struct Binding {
    /// The primitive slug.
    pub primitive: String,
    /// The trigger kind.
    pub trigger_kind: String,
    /// The trigger's board.
    pub board: Option<String>,
    /// The trigger's event.
    pub event: Option<String>,
    /// The event a scheduler binding fires (`config.fire.event`).
    pub fires_event: Option<String>,
    /// The binding id, when the binding carries one.
    pub binding_id: Option<String>,
    /// The entity the trigger watches: its `entity`, or the `board` of a
    /// board trigger (a board is named after its entity).
    pub trigger_entity: Option<String>,
    /// The field an `on_field_change` trigger watches.
    pub trigger_field: Option<String>,
    /// The binding's `config`, verbatim.
    pub config: Value,
    /// The index in `primitive_bindings`.
    pub index: usize,
}

/// What a schema-dialect normalizer had to translate.
#[derive(Debug, Clone, Default)]
pub struct DialectNote {
    /// The JSON pointer.
    pub path: String,
    /// What was translated.
    pub note: String,
}

/// One use of a query from a block.
#[derive(Debug, Clone, Default)]
pub struct QueryUse {
    /// The block's JSON pointer.
    pub path: String,
    /// The block type.
    pub position: String,
    /// The `args` object.
    pub args: Value,
}

/// One declared query.
#[derive(Debug, Clone, Default)]
pub struct Query {
    /// The name.
    pub name: String,
    /// `(name, type)` per parameter.
    pub params: Vec<(String, String)>,
    /// The DAL statement.
    pub stmt: Value,
    /// Every block that names it.
    pub uses: Vec<QueryUse>,
    /// Written as a `dal { … }` literal in the source (the language's
    /// adapter says; a document cannot).
    pub literal: bool,
    /// The index in `queries`.
    pub index: usize,
}

/// One inline statement in a page position (a `stat` or `chart` `value`).
#[derive(Debug, Clone, Default)]
pub struct InlineStatement {
    /// The block's JSON pointer.
    pub path: String,
    /// The block type.
    pub position: String,
    /// The DAL statement.
    pub stmt: Value,
}

/// One script.
#[derive(Debug, Clone, Default)]
pub struct Script {
    /// The name.
    pub name: String,
    /// The kind.
    pub kind: String,
    /// The grants.
    pub grants: Vec<String>,
    /// The inline source, when carried.
    pub source: Option<String>,
    /// The sidecar path (`from "…"`), when carried.
    pub path: Option<String>,
    /// Whether the kind is `component`: a script that renders a UI
    /// component and so takes typed props rather than a trigger.
    pub is_component: bool,
    /// A component's prop names with their types (`(name, type)`).
    pub props: Vec<(String, String)>,
    /// The index in `scripts`.
    pub index: usize,
}

/// One action of a transition.
#[derive(Debug, Clone, Default)]
pub struct Effect {
    /// The board's entity.
    pub board: String,
    /// The transition's event.
    pub event: String,
    /// The action type.
    pub action_type: String,
    /// The payload template.
    pub payload: Value,
    /// The action's JSON pointer.
    pub path: String,
}

/// One rule declaration.
#[derive(Debug, Clone, Default)]
pub struct RuleDecl {
    /// The name.
    pub name: String,
    /// The kind.
    pub kind: String,
}

/// One declared view: a reusable element tree, parameterized by entity
/// records or query results, that a page mounts.
#[derive(Debug, Clone, Default)]
pub struct View {
    /// The name.
    pub name: String,
    /// `(name, kind, of)` per parameter: `kind` is `entity` or `query`.
    pub params: Vec<(String, String, String)>,
    /// The element tree, flattened like a page's blocks.
    pub root: Vec<Block>,
    /// The index in `views`.
    pub index: usize,
}

impl View {
    /// The JSON pointer of this view.
    #[must_use]
    pub fn path(&self) -> String {
        format!("/views/{}", self.index)
    }

    /// How many parameters bind an entity record.
    #[must_use]
    pub fn entity_params(&self) -> usize {
        self.params
            .iter()
            .filter(|(_, kind, _)| kind == "entity")
            .count()
    }
}

/// One contribution.
#[derive(Debug, Clone, Default)]
pub struct Contribution {
    /// The entity receiving the blocks.
    pub target_entity: String,
    /// The blocks.
    pub blocks: Vec<Block>,
}

/// A browser-evaluated predicate position (`visible_when`,
/// `enabled_when`, a form's `visible_if`).
#[derive(Debug, Clone, Default)]
pub struct BrowserPosition {
    /// The JSON pointer.
    pub path: String,
    /// The value.
    pub value: Value,
}

/// A listing's seed prefix, for `seed/foreign-prefix`.
#[derive(Debug, Clone, Default)]
pub struct KnownPrefix {
    /// The listing id.
    pub listing: String,
    /// The prefix its seed ids carry.
    pub prefix: String,
}

/// The normalized document.
#[derive(Debug, Clone, Default)]
pub struct RuleInput {
    /// Document metadata; `None` for a bare schema.
    pub meta: Option<Meta>,
    /// The boards.
    pub boards: Vec<Board>,
    /// The pages.
    pub pages: Vec<Page>,
    /// The navigation slugs.
    pub nav: Vec<String>,
    /// The home slug.
    pub home: Option<String>,
    /// The declared entities.
    pub entities: Vec<Entity>,
    /// The seed.
    pub seed: Option<Seed>,
    /// The primitive bindings.
    pub bindings: Vec<Binding>,
    /// What a normalizer translated.
    pub dialect: Vec<DialectNote>,
    /// The declared queries with their uses.
    pub queries: Vec<Query>,
    /// The inline statements in page positions.
    pub inline_statements: Vec<InlineStatement>,
    /// The scripts.
    pub scripts: Vec<Script>,
    /// Every transition action.
    pub effects: Vec<Effect>,
    /// The tenant may call a hosted model. Absent means the lint is the
    /// CE reading: `effect/infer-requires-ee` fires.
    pub infer_entitled: bool,
    /// The rule declarations.
    pub rules: Vec<RuleDecl>,
    /// The contributions.
    pub contributions: Vec<Contribution>,
    /// The declared views.
    pub views: Vec<View>,
    /// The browser-evaluated positions.
    pub browser_positions: Vec<BrowserPosition>,
    /// The tenant's tier, when the caller knows it.
    pub tier: Option<Tier>,
    /// Other listings' seed prefixes, when the caller knows them.
    pub known_seed_prefixes: Vec<KnownPrefix>,
    /// The document's `catalog { kind … }` (`playbook` turns on the
    /// `playbook/*` rules).
    pub catalog_kind: Option<String>,
}

impl RuleInput {
    /// Every entity name the document knows: the boards', the declared
    /// entities', the seeded ones, the pages' bindings.
    #[must_use]
    pub fn known_entities(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut push = |name: &str| {
            if !name.is_empty() && !out.iter().any(|n| n == name) {
                out.push(name.to_owned());
            }
        };
        for b in &self.boards {
            push(&b.entity);
        }
        for e in &self.entities {
            push(&e.name);
        }
        if let Some(seed) = &self.seed {
            for name in seed.rows.keys() {
                push(name);
            }
        }
        for p in &self.pages {
            if let Some(e) = &p.entity_name {
                push(e);
            }
        }
        out
    }

    /// The declared entity named `name`.
    #[must_use]
    pub fn entity(&self, name: &str) -> Option<&Entity> {
        self.entities.iter().find(|e| e.name == name)
    }
}

/// The string at `v[key]`, or `""` when the key is missing or not a string.
fn str_of(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// The string at `v[key]`, or `None` when the key is missing or not a
/// string.
fn opt_str(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// The string elements of an array, skipping non-strings. `None` or a
/// non-array yields an empty vector.
fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// `idempotency` is `{ "parts": [...] }` in the compiled document. A bare
/// array is accepted so a schema written by hand still reaches the rule.
fn idempotency_parts(v: Option<&Value>) -> Vec<String> {
    let Some(v) = v else {
        return Vec::new();
    };
    if let Some(parts) = v.get("parts") {
        return strings(Some(parts));
    }
    strings(Some(v))
}

/// The actions of a transition, `IfBlock` groups flattened.
fn flatten_actions(actions: Option<&Value>) -> Vec<Value> {
    let mut out = Vec::new();
    for item in actions.and_then(Value::as_array).into_iter().flatten() {
        if let Some(group) = item.get("actions").and_then(Value::as_array) {
            if item.get("condition").is_some() {
                out.extend(group.iter().cloned());
                continue;
            }
        }
        out.push(item.clone());
    }
    out
}

/// A block and the blocks nested in its config, depth first.
fn walk_blocks(items: &[Value], base: &str, out: &mut Vec<Block>) {
    for (i, item) in items.iter().enumerate() {
        let path = format!("{base}/{i}");
        let block_type = str_of(item, "type");
        let config = item.get("config").cloned().unwrap_or(Value::Null);
        out.push(Block {
            id: opt_str(item, "id"),
            block_type,
            config: config.clone(),
            path: path.clone(),
        });
        walk_nested(&config, &format!("{path}/config"), out);
    }
}

/// Arrays of `{ type, … }` objects anywhere under a config are nested
/// blocks (a section's `blocks`, a tab's `blocks`, a column's `blocks`).
fn walk_nested(config: &Value, base: &str, out: &mut Vec<Block>) {
    match config {
        Value::Object(map) => {
            for (k, v) in map {
                walk_nested(v, &format!("{base}/{k}"), out);
            }
        }
        Value::Array(items) => {
            let are_blocks = !items.is_empty()
                && items.iter().all(|i| {
                    i.get("type").and_then(Value::as_str).is_some()
                        && (i.get("config").is_some() || i.get("id").is_some())
                });
            if are_blocks {
                walk_blocks(items, base, out);
            } else {
                for (i, v) in items.iter().enumerate() {
                    walk_nested(v, &format!("{base}/{i}"), out);
                }
            }
        }
        _ => {}
    }
}

/// The block-config keys whose value the browser evaluates, collected into
/// [`RuleInput::browser_positions`].
const BROWSER_KEYS: &[&str] = &["visible_when", "enabled_when", "visible_if"];

/// Record what each block in `blocks` points at: a named query use
/// (appended to the matching [`Query::uses`]; a name with no declared query
/// is skipped here and left to the query rules), an inline DAL statement in
/// a `value` or `source` key, and any [`BROWSER_KEYS`] predicate.
fn collect_positions(
    blocks: &[Block],
    queries: &mut [Query],
    inline: &mut Vec<InlineStatement>,
    browser: &mut Vec<BrowserPosition>,
) {
    for block in blocks {
        let Some(config) = block.config.as_object() else {
            continue;
        };
        if let Some(name) = config.get("query").and_then(Value::as_str) {
            if let Some(q) = queries.iter_mut().find(|q| q.name == name) {
                q.uses.push(QueryUse {
                    path: block.path.clone(),
                    position: block.block_type.clone(),
                    args: config.get("args").cloned().unwrap_or(Value::Null),
                });
            }
        }
        // A `stat`/`chart` value, or the source an `each` element iterates.
        for key in ["value", "source"] {
            if let Some(value) = config.get(key) {
                if value.is_object() && (value.get("Select").is_some()) {
                    inline.push(InlineStatement {
                        path: format!("{}/config/{key}", block.path),
                        position: block.block_type.clone(),
                        stmt: value.clone(),
                    });
                }
            }
        }
        for key in BROWSER_KEYS {
            if let Some(v) = config.get(*key) {
                browser.push(BrowserPosition {
                    path: format!("{}/config/{key}", block.path),
                    value: v.clone(),
                });
            }
        }
    }
}

/// The rule input of a compiled document: the language's `CompiledDoc`
/// JSON, or the FastYoke server's serialized `YokeDoc`, which are the same
/// shape.
///
/// Every section is optional: a missing or mistyped key yields an empty
/// collection or a default value rather than an error, so a partial
/// document still lints. `meta.spec_version` defaults to `"1.0"`, and
/// [`RuleInput::tier`], [`RuleInput::known_seed_prefixes`] and
/// [`RuleInput::infer_entitled`] are left for the caller to fill in.
#[must_use]
// One pass per document section; splitting it would only move the
// section boundaries into function names.
#[allow(clippy::too_many_lines)]
pub fn from_compiled(doc: &Value) -> RuleInput {
    let mut input = RuleInput {
        catalog_kind: doc
            .get("catalog")
            .and_then(|c| c.get("kind"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        ..RuleInput::default()
    };

    if let Some(meta) = doc.get("meta") {
        input.meta = Some(Meta {
            slug: str_of(meta, "slug"),
            name: str_of(meta, "name"),
            tagline: str_of(meta, "tagline"),
            spec_version: opt_str(meta, "spec_version").unwrap_or_else(|| "1.0".to_owned()),
            classification: str_of(meta, "classification"),
            engine: doc.get("engine").is_some_and(|e| !e.is_null()),
        });
    }

    for (bi, b) in doc
        .get("boards")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let terminal = strings(b.get("terminal_states"));
        let states = b
            .get("states")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(si, s)| {
                let name = str_of(s, "name");
                State {
                    path: format!("/boards/{bi}/states/{si}"),
                    terminal: terminal.contains(&name),
                    name,
                    initial: s
                        .get("is_initial")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    // The compiled form carries an `sla` since the language
                    // grew `state X sla <duration>`; documents written
                    // before that simply have no key.
                    sla: s.get("sla").filter(|v| !v.is_null()).cloned(),
                }
            })
            .collect();
        let transitions = b
            .get("transitions")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(ti, t)| Transition {
                event: str_of(t, "event"),
                from: str_of(t, "from"),
                to: str_of(t, "to"),
                guard: t.get("guard").filter(|g| !g.is_null()).cloned(),
                actions: flatten_actions(t.get("actions")),
                index: ti,
                aside: t.get("aside").and_then(Value::as_bool).unwrap_or(false),
                idempotency: idempotency_parts(t.get("idempotency")),
                fail_state: opt_str(t, "fail_state"),
                actors: strings(t.get("actors")),
            })
            .collect();
        let aliases = b
            .get("ui_aliases")
            .map(|a| (str_of(a, "singular"), str_of(a, "plural")));
        input.boards.push(Board {
            entity: str_of(b, "entity_name"),
            ui_aliases: aliases,
            states,
            transitions,
            guarantee: strings(b.get("guarantee")),
            idempotency: idempotency_parts(b.get("idempotency")),
            enforce_actors: b
                .get("enforce_actors")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            index: bi,
            pointer: format!("/boards/{bi}"),
        });
    }

    for board in &input.boards {
        for t in &board.transitions {
            for (ai, a) in t.actions.iter().enumerate() {
                input.effects.push(Effect {
                    board: board.entity.clone(),
                    event: t.event.clone(),
                    action_type: str_of(a, "action_type"),
                    payload: a.get("payload_template").cloned().unwrap_or(Value::Null),
                    path: format!("{}/transitions/{}/actions/{ai}", board.path(), t.index),
                });
            }
        }
    }

    for (pi, p) in doc
        .get("pages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let mut blocks = Vec::new();
        if let Some(items) = p.get("blocks").and_then(Value::as_array) {
            walk_blocks(items, &format!("/pages/{pi}/blocks"), &mut blocks);
        }
        input.pages.push(Page {
            slug: str_of(p, "slug"),
            kind: str_of(p, "kind"),
            entity_name: opt_str(p, "entity_name"),
            has_ext_id: p.get("ext_id").is_some_and(|v| !v.is_null()),
            has_ext_page_path: p.get("ext_page_path").is_some_and(|v| !v.is_null()),
            spa_dir: opt_str(p, "spa_dir"),
            grant: strings(p.get("grant")),
            spa_files: p
                .get("spa_files")
                .and_then(Value::as_object)
                .map(|m| m.keys().cloned().collect())
                .unwrap_or_default(),
            blocks,
            index: pi,
        });
    }

    input.nav = strings(doc.get("navigation"));
    input.home = opt_str(doc, "home");

    for (ei, e) in doc
        .get("entities")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let fields = e
            .get("fields")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|f| Field {
                key: str_of(f, "key"),
                field_type: str_of(f, "type"),
                entity: opt_str(f, "entity"),
                is_pii: f.get("is_pii").and_then(Value::as_bool).unwrap_or(false),
                mask_except: strings(f.get("mask_except")),
                currency: opt_str(f, "currency"),
                options: strings(f.get("options")),
            })
            .collect();
        let locality = e.get("locality");
        input.entities.push(Entity {
            name: str_of(e, "name"),
            kind: opt_str(e, "kind"),
            fields,
            place: locality.and_then(|loc| opt_str(loc, "place")),
            conflict: locality.and_then(|loc| opt_str(loc, "conflict")),
            index: ei,
        });
    }

    if let Some(seed) = doc.get("seed").filter(|s| s.is_object()) {
        let mut rows = BTreeMap::new();
        if let Some(map) = seed.get("entities").and_then(Value::as_object) {
            for (k, v) in map {
                rows.insert(k.clone(), v.as_array().cloned().unwrap_or_default());
            }
        }
        input.seed = Some(Seed {
            rows,
            jobs: seed
                .get("jobs")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
            class: opt_str(seed, "class"),
            depends_on: opt_str(seed, "depends_on"),
        });
    }

    for (index, b) in doc
        .get("primitive_bindings")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let trigger = b.get("trigger").cloned().unwrap_or(Value::Null);
        input.bindings.push(Binding {
            binding_id: opt_str(b, "binding_id"),
            trigger_entity: opt_str(&trigger, "entity").or_else(|| opt_str(&trigger, "board")),
            trigger_field: opt_str(&trigger, "field"),
            config: b.get("config").cloned().unwrap_or(Value::Null),
            index,
            primitive: str_of(b, "primitive"),
            trigger_kind: str_of(&trigger, "kind"),
            board: opt_str(&trigger, "board"),
            event: opt_str(&trigger, "event"),
            fires_event: b
                .get("config")
                .and_then(|c| c.get("fire"))
                .and_then(|f| f.get("event"))
                .and_then(Value::as_str)
                .map(str::to_owned),
        });
    }

    for (qi, q) in doc
        .get("queries")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        input.queries.push(Query {
            name: str_of(q, "name"),
            params: q
                .get("params")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|p| (str_of(p, "name"), str_of(p, "type")))
                .collect(),
            stmt: q.get("stmt").cloned().unwrap_or(Value::Null),
            uses: Vec::new(),
            literal: false,
            index: qi,
        });
    }

    for (si, s) in doc
        .get("scripts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let kind = str_of(s, "kind");
        input.scripts.push(Script {
            name: str_of(s, "name"),
            is_component: kind == "component",
            kind,
            grants: strings(s.get("grants")),
            source: opt_str(s, "source"),
            path: opt_str(s, "path"),
            props: s
                .get("props")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|p| (str_of(p, "name"), str_of(p, "type")))
                .collect(),
            index: si,
        });
    }

    for r in doc
        .get("rules")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        input.rules.push(RuleDecl {
            name: str_of(r, "name"),
            kind: str_of(r, "kind"),
        });
    }

    for (ci, c) in doc
        .get("contributions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let mut blocks = Vec::new();
        if let Some(items) = c.get("blocks").and_then(Value::as_array) {
            walk_blocks(items, &format!("/contributions/{ci}/blocks"), &mut blocks);
        }
        input.contributions.push(Contribution {
            target_entity: str_of(c, "target_entity"),
            blocks,
        });
    }

    for (vi, v) in doc
        .get("views")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let mut root = Vec::new();
        if let Some(items) = v.get("root").and_then(Value::as_array) {
            walk_blocks(items, &format!("/views/{vi}/root"), &mut root);
        }
        let params = v
            .get("params")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|p| (str_of(p, "name"), str_of(p, "kind"), str_of(p, "of")))
            .collect();
        input.views.push(View {
            name: str_of(v, "name"),
            params,
            root,
            index: vi,
        });
    }

    let mut inline = Vec::new();
    let mut browser = Vec::new();
    for page in &input.pages {
        collect_positions(&page.blocks, &mut input.queries, &mut inline, &mut browser);
    }
    for c in &input.contributions {
        collect_positions(&c.blocks, &mut input.queries, &mut inline, &mut browser);
    }
    for v in &input.views {
        collect_positions(&v.root, &mut input.queries, &mut inline, &mut browser);
    }
    input.inline_statements = inline;
    input.browser_positions = browser;
    input
}

/// The rule input of one FSM schema (`schema_json`), in any of the
/// dialects the FastYoke server's validators tolerate: transitions keyed `event_type`,
/// `event` or `on`; the initial state keyed `initial_state` or `initial`;
/// states as a map or an array. Every translation is a [`DialectNote`].
///
/// The schema is the board, so finding paths are pointers into the schema
/// itself (`/transitions/2`, `/states/1`, or `/states/<name>` when `states`
/// is a map), never `/boards/0/…`.
#[must_use]
// One pass per document section; splitting it would only move the
// section boundaries into function names.
#[allow(clippy::too_many_lines)]
pub fn from_schema_json(schema: &Value) -> RuleInput {
    let mut input = RuleInput::default();
    let entity = opt_str(schema, "entity_name")
        .or_else(|| opt_str(schema, "name"))
        .unwrap_or_else(|| "schema".to_owned());
    let (initial, initial_note) =
        match (opt_str(schema, "initial_state"), opt_str(schema, "initial")) {
            (Some(i), _) => (Some(i), None),
            (None, Some(i)) => (Some(i), Some("/initial")),
            (None, None) => (None, None),
        };
    if let Some(path) = initial_note {
        input.dialect.push(DialectNote {
            path: path.to_owned(),
            note: "the initial state is keyed `initial`; the engine reads `initial_state`"
                .to_owned(),
        });
    }
    let terminal = strings(schema.get("terminal_states"));
    let mut states: Vec<State> = Vec::new();
    match schema.get("states") {
        Some(Value::Array(items)) => {
            for (si, item) in items.iter().enumerate() {
                let name = match item {
                    Value::String(s) => s.clone(),
                    other => str_of(other, "name"),
                };
                states.push(State {
                    path: format!("/states/{si}"),
                    initial: initial.as_deref() == Some(name.as_str()),
                    terminal: terminal.contains(&name),
                    sla: item.get("sla").cloned(),
                    name,
                });
            }
        }
        Some(Value::Object(map)) => {
            for (name, item) in map {
                states.push(State {
                    path: format!("/states/{}", pointer_token(name)),
                    initial: initial.as_deref() == Some(name.as_str()),
                    terminal: terminal.contains(name),
                    sla: item.get("sla").cloned(),
                    name: name.clone(),
                });
            }
        }
        _ => {}
    }
    let mut transitions = Vec::new();
    for (ti, t) in schema
        .get("transitions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let (event, note) = if let Some(e) = opt_str(t, "event_type") {
            (e, None)
        } else if let Some(e) = opt_str(t, "event") {
            (e, Some("event"))
        } else if let Some(e) = opt_str(t, "on") {
            (e, Some("on"))
        } else {
            (String::new(), None)
        };
        if let Some(key) = note {
            input.dialect.push(DialectNote {
                path: format!("/transitions/{ti}/{key}"),
                note: format!("the transition is keyed `{key}`; the engine reads `event_type`"),
            });
        }
        transitions.push(Transition {
            event,
            from: str_of(t, "from"),
            to: str_of(t, "to"),
            guard: t.get("guard").filter(|g| !g.is_null()).cloned(),
            actions: flatten_actions(t.get("actions")),
            index: ti,
            aside: t.get("aside").and_then(Value::as_bool).unwrap_or(false),
            idempotency: idempotency_parts(t.get("idempotency")),
            fail_state: opt_str(t, "fail_state"),
            actors: strings(t.get("actors")),
        });
    }
    let aliases = schema
        .get("ui_aliases")
        .and_then(Value::as_object)
        .map(|a| {
            (
                a.get("Job")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                a.get("Jobs")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
            )
        });
    input.boards.push(Board {
        entity,
        ui_aliases: aliases,
        states,
        transitions,
        guarantee: strings(schema.get("guarantee")),
        idempotency: idempotency_parts(schema.get("idempotency")),
        enforce_actors: schema
            .get("enforce_actors")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        index: 0,
        // The schema is the board: its pointers start at the root.
        pointer: String::new(),
    });
    for board in &input.boards {
        for t in &board.transitions {
            for (ai, a) in t.actions.iter().enumerate() {
                input.effects.push(Effect {
                    board: board.entity.clone(),
                    event: t.event.clone(),
                    action_type: str_of(a, "action_type"),
                    payload: a.get("payload_template").cloned().unwrap_or(Value::Null),
                    path: format!("/transitions/{}/actions/{ai}", t.index),
                });
            }
        }
    }
    input
}

/// `name` as one JSON-pointer reference token (RFC 6901): `~` becomes
/// `~0` and `/` becomes `~1`.
fn pointer_token(name: &str) -> String {
    name.replace('~', "~0").replace('/', "~1")
}

/// A JSON object, or an empty one.
#[must_use]
pub fn object_of(v: &Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}
