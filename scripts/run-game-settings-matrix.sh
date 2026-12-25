#!/usr/bin/env bash
set -euo pipefail

tests=(
  game_settings_matrix_compact_100 game_settings_matrix_compact_125
  game_settings_matrix_compact_150 game_settings_matrix_compact_200
  game_settings_matrix_wide_100 game_settings_matrix_wide_125
  game_settings_matrix_wide_150 game_settings_matrix_wide_200
)

for test_name in "${tests[@]}"; do
  cargo test --test game_settings_render "$test_name" -- --exact --test-threads=1
done
