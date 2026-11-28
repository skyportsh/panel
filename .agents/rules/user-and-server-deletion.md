# User & Server Deletion Cleanup

Ensures `skyportd` is notified to stop/remove containers and allocations are freed whenever users or servers are deleted.

## When this applies

- Modifying `Settings\ProfileController::destroy()`, `Admin\UsersController::{destroy,bulkDestroy}()`, `UserDeletionService`, `ServerRemoteUpdateService::delete()`, or any future controller/service/command that deletes `User` or `Server` records.

## Rules

- **CRITICAL**: NEVER delete `User` records directly via `$user->delete()` or `User::query()->whereIn(...)->delete()` in controllers/services — ALWAYS route user deletions through `App\Services\UserDeletionService::{delete,deleteByIds}()` so `skyportd` is notified for every owned server before SQL cascade deletes remove the rows.
- **CRITICAL**: ALWAYS send `ServerRemoteUpdateService::delete($server)` HTTP calls OUTSIDE `DB::transaction()` (never hold DB row locks across daemon HTTP calls), then lock users and owned servers in ascending `id` order inside `DB::transaction()` and retry notification if a concurrent server assignment occurred.
- **CRITICAL**: ALWAYS explicitly release `allocations.server_id = null` and delete owned `Server` rows inside the user deletion transaction rather than relying solely on SQL `ON DELETE CASCADE` / `ON DELETE SET NULL`.
- **ALWAYS** set `$user->exists = false` on the model instance in `UserDeletionService::delete(User $user)` after deletion so `RecordUserActivity` middleware does not attempt to insert a `user_activities` row for a deleted user.
- **ALWAYS** flash a `warning` message in admin deletion flows and emit `Log::warning(...)` whenever any `ServerRemoteUpdateService::delete()` call fails, while still completing the SQL deletion (best-effort, matching `Admin\ServersController::destroy()`).
- **ALWAYS** remove the server from `skyportd`'s `server_registry` BEFORE calling `remove_runtime_and_install_containers(server_id)` in `DELETE /api/daemon/servers/{server_id}` so the background lifecycle reconciler cannot resurrect the container.
- **ALWAYS** cover self-service and admin (single + bulk) user deletion with Pest `Http::fake()` tests asserting `DELETE /api/daemon/servers/{id}`, allocation release, non-target server preservation, self-exclusion in bulk delete, and unreachable-daemon resilience.
