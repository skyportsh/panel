#!/usr/bin/env bash
# Combines cargo-mutants outcomes.json files and fails under the minimum mutation score.
#
#   mutants-gate.sh MIN_SCORE OUTCOMES_JSON...
#
# The score is (caught + timeout) / (caught + timeout + missed); unviable mutants (those that
# don't build) don't count. With no viable mutants there is nothing to score, which passes.
set -euo pipefail

min=$1
shift
if [ "$#" -eq 0 ]; then
    echo "::error::no outcomes.json to score" >&2
    exit 1
fi

jq -s '{
    total_mutants: (map(.total_mutants) | add),
    caught: (map(.caught) | add),
    timeout: (map(.timeout) | add),
    missed: (map(.missed) | add),
    unviable: (map(.unviable) | add)
}' "$@" > combined.json

read -r caught timeout missed unviable total < <(
    jq -r '[.caught, .timeout, .missed, .unviable, .total_mutants] | @tsv' combined.json
)
viable=$((caught + timeout + missed))
echo "mutants: $total (caught $caught, timeout $timeout, missed $missed, unviable $unviable)"
if [ "$viable" -eq 0 ]; then
    echo "no viable mutants to score"
    exit 0
fi

score=$(awk -v k=$((caught + timeout)) -v v="$viable" 'BEGIN { printf "%.2f", 100 * k / v }')
echo "mutation score: ${score}% (minimum ${min}%)"
if awk -v s="$score" -v m="$min" 'BEGIN { exit !(s < m) }'; then
    echo "::error::mutation score ${score}% is under ${min}%; see missed.txt" >&2
    exit 1
fi
