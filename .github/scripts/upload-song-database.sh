#!/usr/bin/env bash

set -euo pipefail

: "${SONG_DATA_PATH:?SONG_DATA_PATH is required}"
: "${R2_BUCKET_NAME:?R2_BUCKET_NAME is required}"
: "${R2_ENDPOINT:?R2_ENDPOINT is required}"
: "${AWS_ACCESS_KEY_ID:?AWS_ACCESS_KEY_ID is required}"
: "${AWS_SECRET_ACCESS_KEY:?AWS_SECRET_ACCESS_KEY is required}"

if [[ ! -f "${SONG_DATA_PATH}/data.json" ]]; then
  echo "missing ${SONG_DATA_PATH}/data.json" >&2
  exit 1
fi

# Jackets are no longer re-hosted: data.json links SEGA's jacket URLs from
# maishift as-is. Existing cover/ objects are left in place for older clients.

aws s3 cp \
  "${SONG_DATA_PATH}/data.json" \
  "s3://${R2_BUCKET_NAME}/data.json" \
  --endpoint-url "${R2_ENDPOINT}" \
  --cache-control "public, max-age=0, must-revalidate" \
  --content-type "application/json"
