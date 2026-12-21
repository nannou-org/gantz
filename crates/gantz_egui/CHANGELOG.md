# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.11.0](https://github.com/nannou-org/gantz/compare/gantz_egui-v0.10.0...gantz_egui-v0.11.0) - 2026-12-21

### Added

- Add a timeline pane with one group per timeline node
- Show and move a playhead in the timeline
- *(gantz_egui)* Draw the timeline element with egui_timeline
- *(gantz_egui)* Add a scheme lexer and syntax colour roles
- *(gantz_core)* let fn bind its connected inputs
- keep node state only for graphs that opt in
- *(gantz_egui)* show the type of an inlet or outlet on its node
- *(gantz_ui)* let a text input show as plain text
- *(gantz_egui)* open the graph of a fn node
- carry node state through copy and paste
- add a keep toggle and a reset for node state
- [**breaking**] define the pattern nodes as data
- define node types as data
- *(gantz_egui)* add an egui mono font option
- *(gantz_egui)* resize a graph body that fills its space
- *(gantz_egui)* fit graph GUIs into the inspector table
- add bound, choice and color GUI elements
- *(gantz_egui)* add a state node for GUI controls to edit
- meter each output channel in the status line
- *(gantz_egui)* give the window controls a corner of their own
- *(gantz_egui)* describe a node on a hover of its frame
- *(gantz_egui)* copy selected log text from a context menu
- *(gantz_egui)* make neutral greys the default palette
- give numbers a start value and a steady width
- *(gantz_egui)* wrap log messages by default
- *(gantz_egui)* set a number's drag speed, trim its right padding
- *(gantz_egui)* show socket docs at once and light the hovered socket
- open panes and settings from the status line
- *(gantz_egui)* set comment lines that start with # as headings
- draw bang, number, expr and inspect nodes flat
- *(gantz_egui)* choose the edge shape in the style settings
- *(gantz_egui)* add GNOME dark and light palettes
- *(gantz_egui)* refine the window's decorations
- *(gantz_egui)* draw the window's own decorations
- *(gantz_egui)* restyle the logs and the node inspector
- show save time, links, audio and vm history in the status line
- *(gantz_egui)* run the scene on under the panes
- *(gantz_egui)* set corners, padding and font per category
- *(gantz_egui)* paint the lock badge of a locked node
- *(gantz_egui)* add wells, a bang ball, range fills and inline code
- *(gantz_egui)* tag node errors and unparsed expr code
- *(gantz_egui)* add patch-only mode and an empty-patch hint
- *(gantz_egui)* add a status line and toasts
- *(gantz_egui)* restyle settings with section pills and switches
- *(gantz_egui)* restyle menus and the node palette, add an app menu
- *(gantz_egui)* show more than one graph with graph panes
- *(gantz_egui)* float rounded panes on the scene
- *(gantz_egui)* add the foundations of the gantz look
- *(gantz_egui)* save, reset and export palettes
- *(gantz_egui)* add palette presets and base16 import
- *(gantz_egui)* add shape settings to the style
- *(gantz_egui)* derive the style from a palette and roles
- [**breaking**] move base graphs into dot namespaces
- [**breaking**] rename old base graph names on load and import

### Fixed

- *(gantz_egui)* follow same-tick log and trace entries
- *(gantz_egui)* keep the edge if inspect node creation fails
- *(gantz_egui)* keep the tray height for any visible pane
- *(bevy_gantz_collab)* Log only actions queued for broadcast
- *(gantz_egui)* Focus the graph when clicking its empty hint
- *(gantz_egui)* Select nodes before the scene processes Delete
- *(gantz_egui)* Keep the floating VM plot labeled with its sampled head
- *(gantz_egui)* Route navigation and keyboard edits to the intended graph
- *(gantz_egui)* Return focus changes from popped-out graph panes
- *(gantz_egui)* use the scene codec when caching node roles
- *(gantz_egui)* Defer edge menu deletions until after drawing
- *(gantz_egui)* Share pending timeline requests across views
- *(gantz_egui)* Resolve timeline pulls in reference views and GUI Preview
- *(gantz_egui)* Keep expr edges on their variables when the code changes
- *(gantz_core)* Keep the arity of a fn lambda the same in every eval
- *(gantz_egui)* keep the sidebar and tray sizes in a rearranged layout
- *(gantz_egui)* hide a closed sidebar from the first frame
- *(gantz_egui)* keep the sidebar width as the window resizes
- *(gantz_egui)* keep a card to the height available
- *(gantz_egui)* give stored palettes the gantz defaults
- *(gantz_egui)* keep cards strictly to their pane's width
- *(gantz_egui)* compile a push from a state node
- *(gantz_egui)* keep a GUI control's edit when it claims the press
- *(gantz_egui)* keep the graphs pane buttons inside its margin
- *(gantz_egui)* clamp the camera zoom to the zoom the scene draws
- *(gantz_egui)* pad bounded dialers with leading zeros
- *(gantz_egui)* dim the card shade of the egui Dark palette
- *(gantz_egui)* settle dots, sockets, controls, cards and the status line
- *(gantz_egui)* take the current role defaults over older saved roles
- *(gantz_egui)* draw a bang as a circle
- *(gantz_egui)* pan before the scene shows, place a new graph's nodes
- *(gantz_egui)* keep cards, logs and window drags in bounds
- *(gantz_egui)* keep content to pane margins, set explicit spacing
- *(gantz_egui)* settle cards, fields, tabs and gaps
- *(gantz_egui)* fit the settings to a narrow pane
- *(gantz_egui)* key the graph scene id on its tab
- *(gantz_egui)* report layout edits from the graph scene

### Other

- *(gantz_egui)* share the node UI pass across panes
- *(egui)* share the expression and branch code editor layout
- *(gantz_egui)* centralize pane metadata and visibility on Pane
- *(egui)* share the log and trace entry table
- *(gantz_egui)* reset only the selected node subtrees
- *(gantz_egui)* share current node instances across pane reads
- Check gantz_egui without tracing and tidy workspace docs
- *(gantz_egui)* Decode the figures of a timeline only when they change
- *(gantz_egui)* Colour the code editors with the scheme lexer
- *(gantz_egui)* Lay out only the visible lines of the steel view
- *(gantz_egui)* Turn on the id clash warning in its test
- *(gantz_egui)* cut repeated lookups from each frame
- *(gantz_egui)* build only the list items in view
- *(gantz_egui)* find menu entries only while a menu shows
- Merge pull request #489 from nannou-org/fix/node-palette-rect
- [**breaking**] make Datum the one data form
- [**breaking**] compose node kinds at run time
- *(gantz_egui)* take the remaining UI colours from style roles
- *(nix)* bump nixpkgs
- [**breaking**] move the format, export and base modules to gantz_edit
- *(gantz_edit)* [**breaking**] make the node codec generic over the node type

## [0.10.0](https://github.com/nannou-org/gantz/compare/gantz_egui-v0.9.0...gantz_egui-v0.10.0) - 2026-10-17

### Added

- flag graphs that a newer gantz synced here
- *(bevy_gantz_collab)* [**breaking**] link the app to a vault
- *(gantz_egui)* add the vault settings

### Fixed

- *(gantz_egui)* re-seed edit buffers when their source changes
- *(gantz_egui)* give each inspected node its own id scope
- *(gantz_egui)* keep duplicates out of the log/trace message window
- *(gantz_egui)* enforce minimum pane sizes
- *(gantz_egui)* keep the vault buttons in reach in a narrow pane

### Other

- *(gantz_core)* [**breaking**] replace the inlet, outlet and delay bools with a role
- [**breaking**] remove the serde-tag node codec
- [**breaking**] move sections, ref resync and NamedRef into gantz_edit
- [**breaking**] add the gantz_edit crate with the view model
- *(gantz_egui)* [**breaking**] remove dead widget and env fns
- *(gantz_egui)* [**breaking**] keep the graph tabs in GantzState
- *(gantz_egui)* restore node instances through one helper
- *(gantz_egui)* share one pane context and render each pane in its own fn
- *(gantz_egui)* split the Gantz widget into modules
- share one fixpoint loop for base sources
- [**breaking**] report every widget action as a response payload
- *(gantz_egui)* shrink the demo to a minimal single-graph host
- Merge pull request #424 from nannou-org/fix/log-trace-dup-window

## [0.9.0](https://github.com/nannou-org/gantz/compare/gantz_egui-v0.8.0...gantz_egui-v0.9.0) - 2026-10-03

### Added

- *(gantz_ca)* replace a name's prefix
- discard unrecognised node settings
- *(gantz_egui)* lock nodes that hold newer data
- *(gantz_egui)* refuse to write back nodes that would lose data
- [**breaking**] give each integer datum one canonical form
- *(gantz_egui)* add a replace action to the node context menu
- *(gantz_egui)* add a bang input mode to number
- *(gantz_ui)* add a dialer prefix attr
- *(gantz_egui)* add an edge curvature style setting
- *(gantz_egui)* add follow-selection toggles to the global settings
- show VM perf samples for the focused head only
- *(gantz_egui)* show plot capacity only in scope mode
- *(gantz_egui)* use label toggles in the plot display row
- *(gantz_egui)* explain mergeable graphs on the merge dropdown

### Fixed

- keep unknown node data through automatic edits
- migrate VM state only between nodes of the same type
- *(bevy_gantz_egui)* resync references after undo, redo and fast-forward
- *(gantz_egui)* wrap the settings subtabs onto new rows

## [0.8.0](https://github.com/nannou-org/gantz/compare/gantz_egui-v0.7.0...gantz_egui-v0.8.0) - 2026-09-28

### Added

- *(gantz_egui)* return the node labels of a parsed .gantz document
- *(gantz_io)* add the main! node
- *(gantz_io)* add the gantz_io crate with the log node

### Fixed

- *(gantz_egui)* gate trace_view behind the tracing feature

### Other

- *(gantz_egui)* move the bang and number nodes into gantz_egui
- *(gantz_core)* move the list node into gantz_core
- [**breaking**] move the pure base source items into gantz_egui
- *(gantz_egui)* drop duplicate tests and merge near-identical ones

## [0.7.0](https://github.com/nannou-org/gantz/compare/gantz_egui-v0.6.1...gantz_egui-v0.7.0) - 2026-09-26

### Added

- *(gantz_egui)* add section::seed_view and sync::named_refs
- *(gantz_pattern)* add pplot node
- *(gantz_egui)* add a bind node holding a node path
- *(gantz_std)* add a list node with a configurable input count
- *(gantz_egui)* render the body preview as a static node
- *(gantz_egui)* preview body GUIs inside the node chrome
- *(gantz_egui)* pick the gui role from a badge on the pane tab
- *(gantz_egui)* split GUI Debug into GUI Preview and GUI Tree panes
- *(gantz_egui)* wrap log messages and shrink the Time column
- *(gantz_egui)* add a pane separator width
- *(gantz_egui)* make the pane separator colour configurable
- *(gantz_egui)* show log time only, date on hover
- *(gantz_egui)* add a per-tab mute toggle to graph tabs
- *(gantz_egui)* export/import the style from the demo host
- *(gantz_egui)* egui style editor in Settings -> Style
- *(gantz_egui)* add StyleConfig and per-context style application

### Fixed

- *(gantz_base)* [**breaking**] prefix the gui element base graphs with ui
- *(gantz_pattern)* keep non-finite values off the plot value axis
- *(gantz_egui)* keep stacked plot rows within the given height
- *(gantz_egui)* frame the GUI Preview and GUI Tree panes like the rest
- *(gantz_egui)* let the log message column shrink
- *(egui)* disable table and grid row striping
- *(gantz_egui)* edit the selected theme's style directly
- *(gantz_egui)* make egui's "Reset style" button theme-aware

### Other

- *(gantz_egui)* do not link the private PlotParams from public docs
- use run_ui in headless egui tests
- *(gantz_egui)* return the plot response from show_plot and share stacked rows
- *(gantz_egui)* share plot look, body and renderer helpers
- write socket, node and unit descriptions without semicolons
- *(gantz_egui)* drop the GUI Debug scratch mode
- group settings sections with ui.group
- *(gantz_egui)* colour log and trace levels from the palette
- trim the per-tab mute comments
- apply review fixes to the comment cleanup
- *(gantz_egui)* simplify comments in ops, response, actions and demo
- *(gantz_ui)* simplify comments and dedupe the UI tree model docs
- *(gantz_egui)* simplify and prune widget comments
- *(gantz_egui)* strong headings without colons in settings
- *(gantz_egui)* cover style application against a real context

## [0.6.1](https://github.com/nannou-org/gantz/compare/gantz_egui-v0.6.0...gantz_egui-v0.6.1) - 2026-08-26

### Added

- *(gantz_core)* emit requires for node-declared steel modules
- *(bevy_gantz_egui)* eagerly refresh gui marker state
- *(gantz_egui)* add the marker-driven GuiDebug mode
- *(gantz_egui)* render NamedRef instances via their gui markers
- *(gantz_egui)* resolve ref-gui embeds in the ui_tree interpreter
- *(gantz_egui)* resolve gui markers via the environment
- *(gantz_egui)* add the Gui marker node
- *(gantz_egui)* handle NestNodes in the demo
- *(gantz_egui)* add nest button to the node context menu
- *(gantz_egui)* add ops::nest_nodes
- *(gantz_egui)* add NestNodes response payload

### Other

- *(gantz_egui)* build the gui-debug scratch engine via new_engine
- *(gantz_egui)* rustfmt
- *(gantz_egui)* cover nest_nodes

## [0.6.0](https://github.com/nannou-org/gantz/compare/gantz_egui-v0.5.0...gantz_egui-v0.6.0) - 2026-07-23

### Added

- *(gantz_egui,bevy_gantz_egui)* join popup polish
- *(gantz_egui)* default the action send rate to ~16ms
- *(collab)* live peer pointers over shared graphs
- *(gantz_egui)* session status dot on Graphs-list rows
- *(gantz_egui)* join sessions from the Graphs pane
- *(gantz_egui,bevy_gantz_collab)* configurable action send rate
- *(collab)* overlay sync progress until the join snapshot arrives
- *(gantz_egui)* action module - wire-encodable node interactions
- *(gantz_egui,gantz_ca)* session revert ops
- *(collab)* relay visibility and a custom relay setting
- *(collab)* joining opens the session tab immediately with progress
- *(gantz_egui)* painted status dots + session indicator on graph tabs
- *(gantz_egui)* collab UI - session row, Settings subtab, payloads
- *(gantz_egui)* session sync ops
- *(egui)* node views and inspector use the instance cache
- *(egui,bevy)* [**breaking**] remove_nodes migrates the instance cache
- *(egui)* [**breaking**] graph_scene retains node instances via the cache
- *(egui,bevy)* plumb NodeInstances through HeadDataMut
- *(egui)* add NodeInstances reified-node cache
- [**breaking**] the working graph is data
- [**breaking**] builtins are data
- *(core,egui)* the node codec seam
- *(ca,collab)* [**breaking**] concrete Registry, verified relays, RawGraph deleted
- *(format)* node-set-free raise
- [**breaking**] flip the app stack onto the concrete data registry
- canonical dehydration gate + skip-if-default serde sweep
- *(gantz_egui)* add the EdgeStyle seam for domain edge styling
- *(gantz_egui)* add the GUI Debug pane
- *(gantz_egui)* interpret controls and their events
- *(gantz_egui)* add the gantz_ui tree interpreter (layout + display)
- *(gantz_egui)* add path-addressed state access to NodeCtx
- *(bevy_gantz_plyphon)* surface per-head derive status via DspHead and a DSP pane
- *(gantz_egui)* extensible top-level panes (ExtPane trait, Pane::Ext)
- *(gantz_collab)* identity, sessions, tickets and the iroh runtime

### Fixed

- *(bevy_gantz_collab,gantz_egui)* batch rate-limited writes, replay all
- *(collab)* move mod and use decls to start of mod
- *(gantz_egui,bevy_gantz_egui,bevy_gantz_collab)* seed merge-commit views at mint
- *(gantz_egui)* list extension panes in the graph-area panes submenu

### Other

- *(gantz_egui)* split ops.rs into session and sync modules
- *(gantz_egui)* dedup node-id, cascade and payload helpers
- remove dead code left by superseded iterations
- cargo fmt + validate-default doc note
- *(egui)* [**breaking**] rename UiNodeInstance to NodeUiInstance
- [**breaking**] purge typed-node CaHash
- [**breaking**] concrete Env, N-free plugins, app node trait retired
- *(egui,format)* [**breaking**] registry-side helpers operate on data
- *(egui)* collapse the five registry traits into one
- *(egui)* [**breaking**] content-aware refs and gui data as registry sections
- *(gantz_egui)* render Plot via its plot fragment
- *(gantz_egui)* render Inspect via its value fragment
- *(gantz_egui)* render Bang via its button fragment
- *(gantz_egui)* render Number via its dialer fragment
- *(gantz_egui)* extract the shared plot leaf renderer
- *(gantz_egui)* named ExtPaneEntry + non_exhaustive ExtPaneCtx

## [0.5.0](https://github.com/nannou-org/gantz/compare/gantz_egui-v0.4.0...gantz_egui-v0.5.0) - 2026-07-12

### Added

- *(core)* AsRefNode reference probe
- *(egui,gantz)* base source selector in the graph config pane
- *(egui)* cross-source base refs
- *(format)* seeded name resolution for ref lowering
- *(egui)* RefExtUi inspector seam
- *(egui)* ref ext integration
- *(egui)* domain-extensible settings subtabs
- *(std,egui,bevy)* export per-domain builtins() lists
- persist pop-out window size across sessions
- *(gantz_egui)* host surface for native pane windows (#271, part 1)
- *(gantz_egui)* pop panes out into windows (#271, part 1)
- *(gantz_plyphon)* multichannel signals as channel-group edges
- *(gantz_egui)* plot accepts Steel vectors + backs the scope with VectorV
- *(gantz_egui)* plot a list-of-lists as stacked per-channel sub-plots
- *(gantz_egui)* collapse the inspector's default state row to one line
- Settings -> Audio tab (status + scheduling lead + mute)
- *(gantz_format_derive)* derive macro for NodeTag
- declare node wire tags at their definition sites
- *(gantz_ca)* last-edit-wins merge resolution
- *(gantz_egui)* conflict resolution strategy selector on the merge row
- *(bevy_gantz_egui)* merge observer and demo arm
- *(gantz_egui)* merge row in the graph config pane
- *(gantz_egui)* merge candidates, previews and the merge_head op
- *(gantz_egui)* scroll the node inspector to the selected node
- *(gantz_egui)* log/trace view filter, options popup, column toggles
- *(gantz)* compose the per-crate node sugars via NodeSugar
- *(gantz_egui)* own its node sugar via EguiSugar
- *(gantz_egui)* node views for number/expr/branch; rename + revert ([#271](https://github.com/nannou-org/gantz/pull/271))
- *(gantz_egui)* full-bleed node views; plot fills its pane ([#271](https://github.com/nannou-org/gantz/pull/271))
- *(gantz_egui)* open a node's UI in a pane to monitor it (#271, part 2)
- *(gantz_egui)* add Select all, Cut and Duplicate command shortcuts
- *(gantz_egui)* add keymap + Settings -> Keybinds panel
- *(node)* add Hz rate mode to tick!
- *(egui)* collapse repeated log/trace entries with an occurrence count
- *(egui)* add center-view to the graph scene context menu
- *(egui)* persist graph camera as centre + zoom, not a rect
- *(egui)* add delete button to edge context menu
- *(number)* dialer UI for bounds, precision and push-eval toggle
- *(egui)* make Settings subtabs vertically scrollable
- *(egui)* expose egui_graph 0.16 snap, grid and align options
- *(plot)* state row in table, drop range labels
- *(plot)* lay min/max out as two columns on one range row
- *(plot)* square corners on no-margin, tidy range row, hover text
- *(plot)* refine inspector, frame and interaction per review
- *(plot)* refine plot node per review feedback
- *(plot)* add a configurable plot node to gantz_egui
- *(bevy_gantz)* drive recompiles from committed CA; commit at edit sites ([#159](https://github.com/nannou-org/gantz/pull/159))
- *(named-ref)* add sync/fork to the node context menu when outdated
- *(gantz_egui)* center the command palette over the graph scene
- add concise descriptions for all builtin and base nodes
- *(gantz_egui)* show node info in the command palette and graphs hover
- *(layout)* one-shot auto-layout & center-view with selection support
- *(palette)* place new nodes under the pointer and select them
- *(ops)* add commit_layout for layout-only commits
- *(comment)* auto-fit comment height to text content
- *(bang)* add a trigger input
- *(expr)* always expose at least one (trigger) input

### Fixed

- *(gantz_egui,bevy_gantz_egui)* carry live layout forward on viewless navigation
- *(gantz_egui)* plot size gets the same interaction-only discipline
- *(gantz_egui)* comment size is written only by genuine interaction
- *(docs)* Various grammatical cleanup in comments
- *(gantz_egui)* polish node-view panes per review ([#271](https://github.com/nannou-org/gantz/pull/271))
- *(plot)* stop leaking a Steel binding per recompile
- *(demo)* key demo associations by graph name instead of commit
- *(expr)* preserve outputs count when editing expression text
- *(gantz_egui)* don't pre-highlight a palette entry on open
- *(gantz_egui)* forward NodeUi::description through pointer/ref impls
- *(comment)* thin selection border with a wide invisible drag band
- *(named-ref)* include `sync` in the content address so toggles persist

### Other

- *(gantz_egui)* size_sync begin/store absorb the shared frame plumbing
- *(bevy)* move DSP settings onto the domain seam
- fix private intra-doc links so `cargo doc` passes
- *(gantz_egui)* fix stale OpenNodeView "Node Views pane" reference
- *(gantz_egui)* extract render_pane + pane_title from TreeBehaviour
- *(dsp)* rename the Audio* abstraction to Dsp*
- rebuild capped sample lists in one pass instead of push_back-per-element
- *(license)* multi-license the repo; require explicit per-crate license
- move NodeTag into dedicated gantz_nodetag crates
- drop typetag from the workspace
- port remaining typetag usages to impl_node_set_serde!
- *(gantz_egui)* side-by-side perf tiles at half height
- *(gantz_egui)* inlet/outlet socket editor as inspector rows
- *(gantz_egui)* grid layout for the Graph Config pane
- *(gantz_egui)* rename CommandPalette to NodePalette
- *(gantz_egui)* make node views first-class top-level tiles ([#271](https://github.com/nannou-org/gantz/pull/271))
- *(gantz_egui)* tidy keybinds panel; rebind New graph to Cmd/Ctrl+T
- *(gantz_egui)* grid layout + context-menu reset for keybinds panel
- represent graphs with plain petgraph::Graph, not StableGraph
- *(egui)* store tile trees under a stable key + add Clear egui memory
- *(widget)* add CheckboxEnabled, use it for range + precision
- *(inspector)* share bound_col for number + plot range rows
- *(number)* terse, hover-documented inspector layout
- house NodeUi response types in response.rs; rename ValidateCommitted
- *(gantz_egui)* NodeUi methods return changed-aware responses
- *(gantz_egui)* show palette descriptions inline instead of a side panel

## [0.4.0](https://github.com/nannou-org/gantz/compare/gantz_egui-v0.3.0...gantz_egui-v0.4.0) - 2026-06-21

### Added

- *(egui)* make the auto-layout socket-aware
- *(named-ref)* extend the reference-cycle guard to paste
- *(named-ref)* guard against reference cycles when adding a NamedRef
- *(egui)* add a "logs: open" inspector row to the log node
- *(egui)* "open logs" on the log node menu; logs hidden by default
- *(egui)* make Settings a toggleable, hideable pane
- *(egui)* move base/demo filters into a filter-options menu button
- *(egui)* closable Logs/Steel tray tabs; Logs open by default
- *(egui)* default the Settings tab to Global
- *(egui)* render Settings subtabs like egui_tiles tabs (no box)
- *(egui)* selected filter colour lerps between text and strong
- *(egui)* base/demo filters + right-click menu in the Graphs pane
- *(egui)* brighten the sidebar toggle on hover
- *(egui)* use a hamburger glyph for the sidebar toggle
- *(egui)* fixed sidebar/tray sizes, subtle arrow toggle, settings polish
- *(egui)* Settings tab with subtabs, tab-hide, reset-layout
- *(egui)* sidebar hamburger + tabbed pane layout
- *(format)* add inline-name export for base.gantz
- *(base)* add pure-primitive node library with per-category demos
- *(gui)* inlet/outlet hover docs

### Fixed

- *(egui)* size Expr/Branch editors to text so lines stop wrapping
- *(egui)* forward NodeUi::context_menu through the Box/&mut wrappers
- Use filter option button glyph that egui can render
- *(egui)* subtle close button on Logs/Steel tabs, like graph tabs
- *(egui)* make the sidebar open/close toggle smaller (24->18pt)
- *(egui)* wider default sidebar; breadcrumb beside toggle, not above
- *(egui)* stop sidebar width growing on reopen; reset pane visibility
- *(egui)* make sidebar/tray draggable again; perf panes off by default
- *(egui)* fixed-px sidebar width + fainter toggle arrow
- *(command-palette)* keep palette open when interacting with scrollbar
- *(base)* stamp base graphs with a fixed timestamp so reset keeps refs valid
- *(gui)* keep socket tooltip width adaptive
- *(gui)* drop description focus on commit

### Other

- *(demo)* render the demo on wgpu instead of glow
- *(deps)* bump bevy 0.18->0.19 and adopt the published egui 0.34 stack
- Disable base nodes by default, provide on_hover text for filter opts
- *(egui)* share a general Tab widget for all tabs
- *(gui)* store inlet/outlet docs on the nodes
- *(gui)* address socket-doc review feedback

## [0.3.0](https://github.com/nannou-org/gantz/compare/gantz_egui-v0.2.0...gantz_egui-v0.3.0) - 2026-06-15

### Added

- *(egui)* repoint parent refs when a nested graph is renamed to root
- *(egui)* resync propagation + fork cascade for nested graphs
- *(egui)* in-place descent + name breadcrumb for nested graphs
- *(egui)* create nested graphs as synced NamedRefs
- *(format)* warn when import clears an absent commit parent
- *(format)* add human/LLM-readable .gantz text format
- *(egui)* soften the diagnostic node glow
- *(std,egui)* log nodes report their emitting node; log view navigates
- *(egui)* highlight selected node spans in steel view with scroll-to
- *(egui)* highlight diagnostic nodes in the graph scene
- *(gui)* thread module artifact and diagnostics to frontends
- *(core)* structured node diagnostics from compile and runtime errors
- *(core)* run module as one steel program; map steel errors to nodes
- *(gui)* surface the compile config in the Graph Config pane
- *(compile)* introduce a compile config
- *(vm)* render the full error cause chain on compile failure
- *(app)* expose the delay node as a builtin
- consolidate frame! nodes into a single multi-source entrypoint ([#201](https://github.com/nannou-org/gantz/pull/201))
- close command palette on click outside
- add Branch node for conditional output activation
- add configurable output count to expr node
- set-based entrypoints with content-addressed IDs
- buffer comment text edits and flush on timeout or mouse activity
- Show on hover text for reset demo button
- add demo graph associations, reset, and UI polish
- add Ctrl+N shortcut to create new graph from scene
- paste nodes at mouse position from context menu
- add right-click context menus to graph scene nodes and background
- add right-click context menus to graph scene
- make node inspector labels act as selection controls
- Update to egui_graph 0.14
- deterministic GantzState HashMap serialization
- deterministic HashMap serialization via sorted keys

### Fixed

- *(egui)* breadcrumb labels, rename validation, nested-ref paste
- *(egui)* capture response payload type identity at emission
- *(egui)* align diagnostic glow to the frame's snapped edges; clip to pane
- *(egui)* match the glow corner radius to the node frame
- *(egui)* replace (not intersect) the glow painter's clip rect
- *(egui)* clip the diagnostic glow in scene-local coordinates
- *(egui)* open selection in new tab when focused head is unnamed
- Remove unnecessary max limit from node frames for expr/branch
- disable inspector UI for immutable nodes
- set comment node min scroll height to one row of the active font
- clip comment node text to frame instead of expanding
- disable inner vscroll on node inspector tables
- branch named nodes with independent commits
- create new commit on graph rename/branch

### Other

- *(egui)* drop redundant explicit intra-doc link targets
- *(egui)* inline the single-use index_path_node_mut
- *(egui)* drop the always-empty GraphScene path threading
- *(demo)* collapse the two apply-moves loops into one helper
- *(egui)* factor sync.rs clone-rewrite-recommit helpers
- *(egui)* collapse per-head views to a single egui_graph::View
- remove inline GraphNode; nested graphs are graph refs
- replace Lowerable trait alias with explicit, minimal bounds
- *(egui)* fix rustdoc warnings under -D warnings
- *(egui)* remove RON from export/import; clipboard uses .gantz text
- *(format)* extract gantz_format crate from gantz_egui
- *(format)* normalize structure into graph/commits/names tables
- *(egui)* rename response::Payload to DynResponse; fix doc link
- *(egui)* return emitted payloads from pane helpers
- *(egui)* replace Cmd queue with dynamic response channel
- *(egui)* extract shared frontend ops into gantz_egui::ops
- apply cargo fmt
- *(gui)* merge CompiledModule into Module; render errors separately
- Merge pull request #228 from mitchmindtree/feat/compile-config
- extract head_immutable to deduplicate immutability checks
- align eval/entry terminology in event and codegen pipeline
- rename eval-fn to entry-fn with shortened hash
- clean up entrypoint API and consolidate eval command pipeline
- lowercase hover text, mention Ctrl+N in "+" tooltip
