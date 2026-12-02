use laravel::prelude::*;

pub fn routes(route: &mut Router) {
    route.fallback(async || laravel::abort(404));
}
