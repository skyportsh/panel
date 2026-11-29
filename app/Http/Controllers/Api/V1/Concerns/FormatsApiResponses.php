<?php

namespace App\Http\Controllers\Api\V1\Concerns;

use Illuminate\Contracts\Pagination\CursorPaginator;
use Illuminate\Contracts\Pagination\LengthAwarePaginator;
use Illuminate\Database\Eloquent\Builder;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\Relation;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Collection;
use Symfony\Component\HttpFoundation\Response;

trait FormatsApiResponses
{
    /**
     * @param  array<string, mixed>  $attributes
     * @param  array<string, mixed>  $meta
     */
    protected function resourceResponse(
        string $object,
        array $attributes,
        int $status = Response::HTTP_OK,
        array $meta = [],
    ): JsonResponse {
        $payload = [
            'object' => $object,
            'attributes' => $attributes,
        ];

        if ($meta !== []) {
            $payload['meta'] = $meta;
        }

        return response()->json($payload, $status);
    }

    /**
     * @param  LengthAwarePaginator<int, mixed>|CursorPaginator<int, mixed>|Collection<int, mixed>  $items
     * @param  callable(mixed): array<string, mixed>  $transformer
     * @param  array<string, mixed>  $meta
     */
    protected function collectionResponse(
        LengthAwarePaginator|CursorPaginator|Collection $items,
        string $object,
        callable $transformer,
        array $meta = [],
    ): JsonResponse {
        if ($items instanceof LengthAwarePaginator) {
            $data = $items->getCollection()
                ->map(fn (mixed $item): array => [
                    'object' => $object,
                    'attributes' => $transformer($item),
                ])
                ->values()
                ->all();

            $meta['pagination'] = [
                'mode' => 'offset',
                'total' => $items->total(),
                'count' => count($data),
                'per_page' => $items->perPage(),
                'current_page' => $items->currentPage(),
                'total_pages' => $items->lastPage(),
                'links' => [
                    'next' => $items->nextPageUrl(),
                    'previous' => $items->previousPageUrl(),
                ],
            ];
        } elseif ($items instanceof CursorPaginator) {
            $collection = collect($items->items());
            $data = $collection
                ->map(fn (mixed $item): array => [
                    'object' => $object,
                    'attributes' => $transformer($item),
                ])
                ->values()
                ->all();

            $meta['pagination'] = [
                'mode' => 'cursor',
                'count' => count($data),
                'per_page' => $items->perPage(),
                'next_cursor' => $items->nextCursor()?->encode(),
                'previous_cursor' => $items->previousCursor()?->encode(),
                'has_more_pages' => $items->hasMorePages(),
                'links' => [
                    'next' => $items->nextPageUrl(),
                    'previous' => $items->previousPageUrl(),
                ],
            ];
        } else {
            $data = $items
                ->map(fn (mixed $item): array => [
                    'object' => $object,
                    'attributes' => $transformer($item),
                ])
                ->values()
                ->all();

            $meta['pagination'] = [
                'mode' => 'collection',
                'total' => count($data),
                'count' => count($data),
            ];
        }

        return response()->json([
            'object' => 'list',
            'data' => $data,
            'meta' => $meta,
        ]);
    }

    protected function emptyResponse(int $status = Response::HTTP_NO_CONTENT): JsonResponse
    {
        return response()->json(null, $status);
    }

    protected function errorResponse(
        string $code,
        int $status,
        string $detail,
        ?string $field = null,
    ): JsonResponse {
        $error = [
            'code' => $code,
            'status' => (string) $status,
            'detail' => $detail,
        ];

        if ($field !== null) {
            $error['source'] = ['field' => $field];
        }

        return response()->json([
            'message' => $detail,
            'errors' => [$error],
        ], $status);
    }

    protected function boundedPerPage(Request $request): int
    {
        $default = max(1, (int) config('api.pagination.default_per_page', 25));
        $max = max($default, (int) config('api.pagination.max_per_page', 100));

        return min($max, max(1, $request->integer('per_page', $default)));
    }

    /**
     * @param  list<string>  $allowed
     * @return list<string>
     */
    protected function requestedIncludes(Request $request, array $allowed): array
    {
        $raw = $request->query('include');

        if (! is_string($raw) || trim($raw) === '') {
            return [];
        }

        $requested = array_map('trim', explode(',', $raw));

        return array_values(array_intersect($allowed, $requested));
    }

    /**
     * @template TModel of Model
     *
     * @param  Builder<TModel>|Relation<Model, Model, mixed>  $query
     * @return LengthAwarePaginator<int, TModel>|CursorPaginator<int, TModel>
     */
    protected function paginateQuery(Builder|Relation $query, Request $request): LengthAwarePaginator|CursorPaginator
    {
        $perPage = $this->boundedPerPage($request);

        if ($request->query('pagination') === 'cursor' || $request->filled('cursor')) {
            return $query->cursorPaginate($perPage)->withQueryString();
        }

        return $query->paginate($perPage)->withQueryString();
    }
}
