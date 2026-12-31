#!/usr/bin/env bash
# Usage: PILOT_SECRET=... STRANGER_SECRET=... ./scripts/auth_checks.sh

TOKEN_URL=http://localhost:8080/realms/sapience/protocol/openid-connect/token
API=http://localhost:8087/v1/clusters

# get_token <client_id> <secret> [scope]
get_token() {
  curl -sf -X POST "$TOKEN_URL" \
    -d grant_type=client_credentials \
    -d client_id="$1" \
    -d client_secret="$2" \
    ${3:+-d scope="$3"} \
  | jq -re .access_token
}

# call <label> <token>
call() {
  echo "== $1"
  curl -s -o /dev/stdout -w '\nHTTP %{http_code}\n' -X POST "$API" \
    -H "Content-Type: application/json" \
    -H "Authorization: Bearer $2" \
    -d @request.json
  echo
}

# Case 4: valid token, no cluster:write scope → 403 insufficient_scope
T=$(get_token pilot-client "$PILOT_SECRET")          || { echo "token request failed"; exit 1; }
call "pilot-client, no scope (expect 403 insufficient_scope)" "$T"

# Case 5: valid token with cluster:write → 200
T=$(get_token pilot-client "$PILOT_SECRET" cluster:write) || { echo "token request failed"; exit 1; }
call "pilot-client with cluster:write (expect 200)" "$T"

# Case 6: valid token, client not in the tenants map → 403 unknown_client
T=$(get_token stranger-client "$STRANGER_SECRET" cluster:write) || { echo "token request failed"; exit 1; }
call "stranger-client with cluster:write (expect 403 unknown_client)" "$T"
