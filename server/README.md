# Workbench server

The server keeps the records that the workbench apps share, and serves the pages of **LWBench**, the app for running a lab. People open it in a browser.

This is its first step. So far it has:

- **First setup**: the first administrator and the labs, once.
- **Sign-in** with an email and a password.
- **Devices**: a list of every lab's devices, with a search.
- **Register a device**: it gets a permanent ID, such as `WB-7K3M-Q2XA`, and a label with a QR code to print. The ID never changes, so a renamed device keeps its label.
- **Calibrations**: what each device is corrected by, from when and for how long, with the certificate. The page shows which have ended and which end soon.
- **Setup**: the labs, the people, and what each person is in each lab.
- **A history** of every device, calibration, lab and person: who changed what, when and why.

| | Sees | Changes |
| --- | --- | --- |
| **Member** of a lab | Every lab's devices, and the people of their own labs | Nothing yet |
| **Lab manager** | Every lab's devices, and all people | Their labs' devices and calibrations, and who is in their labs |
| **Administrator** | Everything | Everything |

To let somebody in, open **Setup** and choose **Add a person**. The server sends no mail: it shows you a link, which you send them yourself. With it they choose their own password. It works once, for 7 days.

## How calibrations work

- A corrected reading is the reading **times** a factor, **plus** a number. Most calibrations use only the factor.
- A new calibration does not change the one before it. Each reading gets the one that was in force on its own day.
- You say how long a calibration lasts, in days or months, or until the next one. A warning comes 30 days before the end, or in the last quarter of a short one.
- When one has ended, the device has none for that reading until you add a new one. An older one never comes back.
- A swapped sensor ends its calibration: open the calibration and choose **End this calibration**.
- Days are those of the lab that owns the device, by the time zone in **Setup**.
- Certificates are kept in the database, so a backup holds them too.

## Try it on your computer

You need [Docker](https://docs.docker.com/get-started/get-docker/). In this folder (`server`):

1. Make the settings file, with a random password between the server and its database:

   ```sh
   echo "WORKBENCH_DATABASE_PASSWORD=$(openssl rand -hex 24)" > .env
   ```

   On Windows, copy `.env.example` to `.env` and type a long random password of letters and digits after the `=`.

2. Start the server. The first time takes several minutes, because Docker compiles it:

   ```sh
   docker compose up --detach --build
   ```

3. Read the setup code in the log:

   ```sh
   docker compose logs server
   ```

4. Open <http://localhost:8080> and fill in the form.

`docker compose stop` stops it and keeps the records. **`docker compose down --volumes` deletes the records for good.**

## Before other people use it

As it starts here, only the computer it runs on can open it. On a rented server it needs an address of its own and HTTPS in front of it, because passwords must not travel over plain HTTP. That part is not in this folder yet. Once there is HTTPS, set `WORKBENCH_ADDRESS` in `.env` to the `https://` address.

## Backups

Make one each day, and keep it on another computer:

```sh
docker compose exec -T database pg_dump --username workbench workbench > backup.sql
```

A backup holds the whole database, with the email addresses and the scrambled passwords, so keep it private. To go back to one (**this replaces the records that are there now**):

```sh
docker compose stop server
docker compose exec -T database dropdb --username workbench workbench
docker compose exec -T database createdb --username workbench workbench
docker compose exec -T database psql --username workbench --quiet --set ON_ERROR_STOP=1 workbench < backup.sql
docker compose start server
```

## Updates

Make a backup first. Then get the new version and start it, which also brings the database up to date:

```sh
git pull
docker compose up --detach --build
```

## A forgotten password

An administrator, or a manager of all the person's labs, opens the person in **Setup** and makes a new link, with which they choose a new password.

If the only administrator has forgotten theirs, the server itself can give a new one:

```sh
docker compose run --rm server workbench-server new-password someone@example.org
```

It shows a new random password once, and signs the person out everywhere.

## Settings

| Variable | What it says | If it is not set |
| --- | --- | --- |
| `DATABASE_URL` | Where the database is | The server does not start. `compose.yaml` sets it. |
| `WORKBENCH_ADDRESS` | The address people open | `http://localhost:8080` |
| `WORKBENCH_LISTEN` | The address and port the server listens on | `127.0.0.1:8080`, and `0.0.0.0:8080` inside Docker |
| `RUST_LOG` | How much goes in the log | `info` |

## Working on it

- `../records` holds the records themselves and their rules, without a database or a page. SWBench and MWBench will use it too.
- `migrations` holds the database's tables. A migration that has been merged is never edited: a change is a new file.
- `src/store.rs` is the only place that talks to the database, `src/account.rs` has the passwords and sign-in, and `src/web` the pages.

The tests of the pages need a PostgreSQL server, and make and remove databases of their own in it. Without the variable they do nothing:

```sh
WORKBENCH_TEST_DATABASE_URL=postgres://postgres@localhost cargo test -p workbench-server
```

`tests/docker.sh` tries everything above in Docker. GitHub runs both for each pull request.

The pages use the typeface [IBM Plex](https://github.com/IBM/plex), under the license in `static/fonts/LICENSE`.
