# Server Ownership Security

Enforces tenant isolation whenever a server's owner (`servers.user_id`) is reassigned.

## When this applies

- Modifying `Admin\ServersController::update()`, `Client\ServerUsersController::store()`, `Client\ServerInterconnectController::{store,join,addServer}()`, `ServerConfigurationService::payload()`, `Interconnect`, `ServerUser`, or any future endpoint/service that changes `servers.user_id`.

## Rules

- **CRITICAL**: Whenever `servers.user_id` changes, ALWAYS atomically (inside the same `DB::transaction()` under `lockForUpdate()`) detach all `interconnect_server` pivot rows for the server, prune any affected `Interconnect` records that now have zero servers (`doesntHave('servers')->delete()`), and delete all `server_users` rows for the server (`$lockedServer->serverUsers()->delete()`).
- **CRITICAL**: NEVER remove interconnects or subusers when `servers.user_id` does not change on a regular server update (always compare `(int) $lockedServer->user_id !== (int) $validated['user_id']`).
- **CRITICAL**: ALWAYS wrap client-side subuser creation (`ServerUsersController::store`) and interconnect attachment (`ServerInterconnectController::{store,join,addServer}`) in `DB::transaction()` with `Server::query()->lockForUpdate()` and re-check `authorizeOwnerOrAdmin()` under the lock (locking multiple servers in ascending `id` order) to prevent TOCTOU re-insertion during concurrent ownership reassignment.
- **ALWAYS** filter `$server->interconnects` in `ServerConfigurationService::payload()` to `$ic->user_id === $server->user_id && $ic->node_id === $server->node_id` with `->values()->all()` as defense-in-depth against stale cross-tenant or cross-node interconnect leakage to `skyportd`.
- **ALWAYS** refresh `$server` after the ownership-change transaction before pushing `ServerRemoteUpdateService::push()` so `skyportd` receives the updated owner and empty `interconnects` list.
- **ALWAYS** cover ownership reassignment cleanup (solo interconnect deletion, shared interconnect preservation, subuser revocation including promoted subuser, WebSocket/console denial, same-owner preservation with string `user_id`, rollback safety, and `ServerConfigurationService::payload()` filtering) in `tests/Feature/Admin/ServersTest.php`.
