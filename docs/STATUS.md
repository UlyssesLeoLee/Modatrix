# Implementation status

Implemented in source: GLB framing validation, P2 PGM reader, mask IoU/difference metrics, basic MCP stdio initialize/tools/list/call, CI workflow.

Not yet implemented: calibrated multi-view camera solving, 2.5D fusion, production rendering, transactional glTF accessor editing, rig/skin/morph/animation editing, feedback-to-GeometryDelta execution, ChatGPT hosted image handoff, remote MCP authentication/deployment.

Release criterion: only mark a feature complete when executable code, deterministic fixtures, automated tests and green CI evidence exist. Do not claim production readiness until independent GLB viewer round-trip and end-to-end feedback loop tests pass.
