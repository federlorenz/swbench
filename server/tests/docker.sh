#!/usr/bin/env bash
# Starts the server as README.md says, registers a device, makes a backup,
# restores it into an empty database, and finds the device again. It deletes
# everything it made, so it refuses to run where a server is already set up.
set -euo pipefail
cd "$(dirname "$0")/.."
if [ -e .env ]; then
  echo "There is a .env here already. This test is for a computer without a server." >&2
  exit 1
fi
work=$(mktemp -d)
clean_up() {
  status=$?
  if [ $status -ne 0 ]; then docker compose logs --tail 40 || true; fi
  docker compose down --volumes || true
  rm -rf .env "$work"
  exit $status
}
echo "WORKBENCH_DATABASE_PASSWORD=$(openssl rand -hex 24)" > .env
trap clean_up EXIT

page=http://localhost:8080
browse() {
  curl --silent --show-error --fail-with-body --cookie "$work/cookies" --cookie-jar "$work/cookies" \
    --header "Sec-Fetch-Site: same-origin" "$@"
}
wait_for_it() {
  curl --silent --fail --retry 60 --retry-delay 1 --retry-all-errors --output /dev/null $page/health
}

docker compose up --detach --build
wait_for_it
code=$(docker compose logs server | sed -n 's/.*setup code: //p')
browse --output /dev/null --data-urlencode "code=$code" --data-urlencode "name=Test" \
  --data-urlencode "email=test@example.org" --data-urlencode "password=$(openssl rand -hex 12)" \
  --data-urlencode "labs=Lab A" $page/first-setup
lab=$(browse $page/devices/new | sed -n 's/.*<select id="lab" name="lab"><option value="\([^"]*\)".*/\1/p')
browse --output /dev/null --data-urlencode "name=Logger 014" --data "kind=logger&maker=&model=&serial=&lab=$lab" \
  $page/devices
browse $page/devices | grep --quiet "Logger 014"

# The commands of README.md, in its order.
docker compose exec -T database pg_dump --username workbench workbench > "$work/backup.sql"
docker compose stop server
docker compose exec -T database dropdb --username workbench workbench
docker compose exec -T database createdb --username workbench workbench
docker compose exec -T database psql --username workbench --quiet --set ON_ERROR_STOP=1 workbench < "$work/backup.sql"
docker compose start server
wait_for_it
browse $page/devices | grep --quiet "Logger 014"

docker compose run --rm -T server workbench-server new-password test@example.org > "$work/new"
password=$(sed -n '3p' "$work/new")
browse $page/devices | grep --quiet "Logger 014" && { echo "the old sign-in still works" >&2; exit 1; }
browse --output /dev/null --data-urlencode "email=test@example.org" --data-urlencode "password=$password" $page/sign-in
browse $page/devices | grep --quiet "Logger 014"
echo "Everything works."
