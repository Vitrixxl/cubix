# Serveur (api)

Rust, `hyper` sur `tokio`, et SQLite embarqué (`rusqlite`). Le binaire `cubix-api` sert les API HTTP et
WebSocket et, quand elle est construite (`CUBIX_WEB_DIR`, sinon `dist/web`), l’application web.
Voir le [README principal](../README.md) pour `docker compose up` et `bun run dev:docker`.

## Construire et lancer

```sh
bun run build:api                         # = cargo build → api/target/debug/cubix-api
cd api && cargo build --features seed     # avec la commande `cubix-api seed` (images de dev uniquement)
cd api && cargo build --release           # pour mesurer, ou mettre en service sans image
api/target/debug/cubix-api --port 3000    # ou `bun run start` (port 47129 par défaut)
```

Il faut un compilateur C (SQLite, `aws-lc`). `data/{catalog,puzzles,method-ids}.json`, `schema.sql` et
`query-indexes.sql` sont dans le binaire, comme les autorités de certification : il n’a besoin d’aucun autre fichier.

Le binaire se lance depuis tout répertoire. La base est choisie par `CUBIX_DB` ; initialisation et
migrations sont automatiques (`--init-db` ne fait que cela). Autres commandes : `--version`,
`--host`, `--port`, `admin-token [--revoke]` (ou `--admin-token`), `seed`, `--import-history <user>`.
Un `.env` du répertoire courant ou de ses parents est chargé au démarrage, sans écraser l’environnement.

L’image de production est le `Dockerfile` racine. Le compilateur y tourne toujours sur la machine qui construit et vise
l’architecture demandée : `docker build --platform linux/arm64 .` depuis un PC x86 n’émule que la petite étape finale.
`FEATURES=seed` donne l’image de dev (`compose.dev.yaml`).

## Tests

```sh
bun run test:api                                                     # vrais binaires, bases temporaires
cd api && cargo clippy --all-targets --features seed && cargo test --features seed
```

Les tests `tests/*.test.ts` lancent `api/target/debug/cubix-api` (`CUBIX_API_BIN` pour un autre binaire).
`bun run stress` mesure le serveur sous charge (variables `CUBIX_STRESS_*` dans `scripts/stress-api.ts`,
rapport par `python3 scripts/stress-report.py artifacts/<test>`).

## Conventions

- Une seule caisse, un fichier par domaine (`api.rs`, `social.rs`, `coaching.rs`…), ses tests à la fin.
- Commentaires en anglais simple, courts, qui expliquent le *pourquoi*.
- Rien de ce qui vient du réseau ou de la base ne fait paniquer le serveur. Un gestionnaire qui panique quand même répond
  500, une tâche de la base qui panique ne perd que sa requête.
- JSON (`value.rs`) : `Value` et `json!`. Il s’écrit toujours de la même façon (clés triées, nombres comme les anciennes
  applications les attendent) : c’est pourquoi ce n’est pas `serde_json`. Lire : `body["name"]` (nul si absent), `as_str`,
  `text`, `as_i64` (refuse 1.5 et 1.0), `as_f64`, `items`.
- Erreurs (`error.rs`) : `fail(404, "…")`, `ApiError::validation()` (422), `ApiError::internal(err)` (journalisée, 500, sans
  détail pour le client). Les messages sont traduits par le client : `bun scripts/i18n-extract.ts` les relève
  (`fail(…, "…")`, `ApiError::new(…, "…")` et constantes `const X: &str = "…"`).
- Base (`db.rs`) : une connexion écrit, quatre lisent, chacune sur son fil. Aucun SQL ailleurs que dans
  `state.db.call(move |db| …)` (l’écriture, un appel à la fois) ou `state.db.read(move |db| …)` (lecture seule, en
  parallèle) : une tâche du réseau n’attend jamais SQLite. Aides : `all`, `one`, `required(db, sql, params, message404)`,
  `cell`, `exec`, `has_column`, `add_column`. Les textes SQL sont des constantes et les valeurs des paramètres : chaque
  requête reste préparée.
- HTTP (`http.rs`, `main.rs`) : `route` choisit la réponse ; `req.read(limite)` lit un corps (413 au-delà), `answer` écrit
  un résultat, compressé quand le client l’accepte.
- La base reste celle d’avant : une migration doit laisser une base que la version précédente sait encore ouvrir.

## Administration

`cubix-api admin-token` génère un jeton `cbx_admin_` + 64 caractères hexadécimaux, n’en stocke que
le SHA-256 dans `admin_access` et l’affiche une fois ; le relancer le remplace et ferme toutes les
sessions admin, `--revoke` désactive l’administration. La commande fonctionne serveur en marche
(WAL). `POST /api/admin/login` prend `{"token"}` (5 essais / 15 min / IP) et pose le cookie
`cubix_admin` (HttpOnly, SameSite=Strict, un jour). Sans jeton, les routes admin répondent 503.

Les routes `/api/admin/*` (vue d’ensemble, journal des requêtes, IP, comptes, révocation et
suppression d’un compte, socket `/api/admin/live`) exigent ce cookie, répondent `no-store`, et
les écritures vérifient l’origine. Le journal est écrit par lots en arrière-plan et vidé à l’arrêt
(SIGTERM). Rétention : 30 jours, 200 000 lignes ordinaires et 50 000 importantes ; agrégats par IP
90 jours, activité quotidienne des comptes 400 jours (`activity.rs`).

`CUBIX_ADMIN_PASSWORD` sert uniquement aux envois de l’APK et des mises à jour mobiles
(`PUT /api/mobile/apk`, `Authorization: Bearer …`). Il ne suffit pas à pousser du code : le
manifeste des mises à jour à la volée arrive signé (servi tel quel avec `expo-signature`,
`release.rs`). La clé privée reste sur la machine de déploiement (`~/.config/cubix/keys`, voir
mobile/README.md) ; le serveur ne vérifie rien, les téléphones si. Le numéro de build (`CUBIX_BUILD_NUMBER`, date
du commit en minutes) et `CUBIX_COMMIT` viennent de `/app/.env`, écrit par le `Dockerfile`.

Sauvegardes (`backup.rs`) : dix minutes après le démarrage puis toutes les 24 h, le serveur copie la
base par `VACUUM INTO` (connexion à part, l’application n’est pas bloquée) dans
`backups/cubix-AAAA-MM-JJ.db` à côté de `CUBIX_DB` (`/var/lib/cubix/backups` en production), garde
les 7 dernières et ne touche à aucun autre fichier. `CUBIX_BACKUP_DIR` change le répertoire, `off`
désactive. `cubix-api backup [chemin]` fait une copie tout de suite, serveur en marche, par exemple
pour une copie hors site : `docker exec <conteneur> cubix-api backup /var/lib/cubix/offsite.db`.
