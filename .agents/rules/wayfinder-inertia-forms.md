# Wayfinder & Inertia Forms

Prevents 405 Method Not Allowed errors and silent wrong-endpoint submissions when wiring Wayfinder route helpers to Inertia's `<Form>` component.

## When this applies

- Creating or modifying any React component using `@inertiajs/react` `<Form>`, or importing Wayfinder helpers from `@/routes/*` or `@/actions/*` for form submissions.

## Rules

- **CRITICAL**: NEVER spread a bare Wayfinder route invocation (`{...routeFn()}`) into `<Form>`. `routeFn()` returns `{ url, method }` (`RouteDefinition`), which leaves `<Form>`'s `action` prop as `""` and submits to the current page URL (`PUT /settings/security` -> `405 Method Not Allowed`). ALWAYS spread `{...routeFn.form()}` (returns `{ action, method }` with `_method` spoofing for `PUT`/`PATCH`/`DELETE`), or pass `action={routeFn()}` explicitly.
- **CRITICAL**: ALWAYS import and call the Wayfinder export matching the target HTTP verb (e.g. `email.form()` for `POST /forgot-password`, NEVER `request()` which is `GET /forgot-password`), and keep `wayfinder({ formVariants: true })` enabled in `vite.config.ts`.
- **ALWAYS** verify that `<Form>` targets for non-current-page routes (`settings/security.tsx`, `auth/reset-password.tsx`, `auth/forgot-password.tsx`, two-factor modals) emit a non-empty `action` attribute pointing to the backend endpoint rather than the current view URL.
- **ALWAYS** cover form submissions (including `POST` with `?_method=PUT` spoofing where used by Wayfinder `.form()`) in Pest feature tests and rebuild/verify the frontend bundle when changing `<Form>` bindings.
