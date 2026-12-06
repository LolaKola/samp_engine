# Codegen bridge (TS + Rust + Tauri)

## Roles
- **TypeScript `codegen.ts`**: full walk of visual graph for live Code tab (exec, branch, natives with ref outs).
- **Rust `codegen_rs.rs`**: `generate_pawn_from_json` — skeleton/CI; expand to share algorithm as schema stabilizes.
- **Tauri command**: `generate_pawn_from_json(json)`.

## Native pins
`inc_parser` marks `&` params as `is_ref: true` → visual **output** pins
(e.g. `GetPlayerPos(playerid, &Float:x, &Float:y, &Float:z)` → inputs: playerid; outs: x,y,z + Success).

## Schema
`VisualProject` JSON is the contract between TS store and Rust.
