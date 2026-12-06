/** Overlap log shown on the conflict prediction screen.
 *
 * The leading lines are `crates/jarvis-codegraph/fixtures/replay.jsonl`.
 * The last line assigns `fixtures/conflict.json` to the card that holds that path.
 * The screen folds this text. It does not index a repository.
 */
export const FIXTURE_JSONL = `{"id":"login-1","seq":1,"ts_ms":1000,"org_id":"amaris","project_id":"jarvis","card_id":"c-login","kind":{"type":"spec_touched_paths_recorded","spec_ref":"fixtures/specs/login.md","paths":["src/auth/login.rs"]}}
{"id":"login-2","seq":2,"ts_ms":1000,"org_id":"amaris","project_id":"jarvis","card_id":"c-login","kind":{"type":"overlap_predicted","graph_label":"MOCK","expanded_paths":["src/api/routes.rs","src/auth/login.rs"],"overlaps":[],"threshold_per_ten_thousand":0,"warned":false}}
{"id":"login-3","seq":3,"ts_ms":1000,"org_id":"amaris","project_id":"jarvis","card_id":"c-login","kind":{"type":"files_claimed","paths":["src/auth/login.rs"],"modules":[]}}
{"id":"session-1","seq":1,"ts_ms":2000,"org_id":"amaris","project_id":"jarvis","card_id":"c-session","kind":{"type":"spec_touched_paths_recorded","spec_ref":"fixtures/specs/session.md","paths":["src/auth/session.rs"]}}
{"id":"session-2","seq":2,"ts_ms":2000,"org_id":"amaris","project_id":"jarvis","card_id":"c-session","kind":{"type":"overlap_predicted","graph_label":"MOCK","expanded_paths":["src/auth/login.rs","src/auth/session.rs"],"overlaps":[{"card_id":"c-login","shared_paths":["src/auth/login.rs"],"overlap_per_ten_thousand":5000}],"threshold_per_ten_thousand":0,"warned":true}}
{"id":"session-3","seq":3,"ts_ms":2000,"org_id":"amaris","project_id":"jarvis","card_id":"c-session","kind":{"type":"files_claimed","paths":["src/auth/session.rs"],"modules":[]}}
{"id":"audit-1","seq":1,"ts_ms":3000,"org_id":"amaris","project_id":"jarvis","card_id":"c-audit","kind":{"type":"spec_touched_paths_recorded","spec_ref":"fixtures/specs/audit.md","paths":["src/auth/login.rs"]}}
{"id":"audit-2","seq":2,"ts_ms":3000,"org_id":"amaris","project_id":"jarvis","card_id":"c-audit","kind":{"type":"overlap_predicted","graph_label":"MOCK","expanded_paths":["src/api/routes.rs","src/auth/login.rs"],"overlaps":[{"card_id":"c-login","shared_paths":["src/api/routes.rs","src/auth/login.rs"],"overlap_per_ten_thousand":10000},{"card_id":"c-session","shared_paths":["src/auth/login.rs"],"overlap_per_ten_thousand":5000}],"threshold_per_ten_thousand":0,"warned":true}}
{"id":"audit-3","seq":3,"ts_ms":3000,"org_id":"amaris","project_id":"jarvis","card_id":"c-audit","kind":{"type":"claim_sequenced","after":["c-login"],"paths":["src/auth/login.rs"],"modules":[]}}
{"id":"billing-1","seq":1,"ts_ms":4000,"org_id":"amaris","project_id":"jarvis","card_id":"c-billing","kind":{"type":"spec_touched_paths_recorded","spec_ref":"fixtures/specs/billing.md","paths":["src/billing/invoice.rs"]}}
{"id":"billing-2","seq":2,"ts_ms":4000,"org_id":"amaris","project_id":"jarvis","card_id":"c-billing","kind":{"type":"overlap_predicted","graph_label":"MOCK","expanded_paths":["src/billing/invoice.rs"],"overlaps":[],"threshold_per_ten_thousand":0,"warned":false}}
{"id":"billing-3","seq":3,"ts_ms":4000,"org_id":"amaris","project_id":"jarvis","card_id":"c-billing","kind":{"type":"files_claimed","paths":["src/billing/invoice.rs"],"modules":[]}}
{"id":"conflict-1","seq":4,"ts_ms":5000,"org_id":"amaris","project_id":"jarvis","card_id":"c-login","kind":{"type":"conflict_assigned","path":"src/auth/login.rs","base":"fn login() {}\\n","ours":"fn login() { audit(); }\\n","theirs":"fn login() { trace(); }\\n","label":"MOCK","return_lane":"working"}}
`;
