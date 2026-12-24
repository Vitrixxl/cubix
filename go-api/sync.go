package main

// Durable, idempotent uploads and an incremental, account-scoped change feed.
// Every mutation bumps the owner's cursor; live sockets stream its changed entities to other devices.

import (
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"strconv"
	"strings"
)

var syncTables = []string{"sessions", "solves", "learned_cases", "learning_group_orders", "personal_entries"}

func syncMigrate(db *Conn) error {
	existing, err := dbOne(db, "SELECT name FROM sqlite_master WHERE name='sync_changes'")
	if err != nil {
		return err
	}
	fresh := existing == nil
	if err := db.ExecBatch(`BEGIN IMMEDIATE;
        CREATE TABLE IF NOT EXISTS sync_receipts (
          user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
          operation_id TEXT NOT NULL, payload TEXT NOT NULL, result TEXT NOT NULL,
          PRIMARY KEY(user_id,operation_id));
        CREATE TABLE IF NOT EXISTS sync_changes (
          seq INTEGER PRIMARY KEY AUTOINCREMENT, user_id TEXT NOT NULL,
          kind TEXT NOT NULL, entity_id INTEGER NOT NULL, deleted INTEGER NOT NULL DEFAULT 0,
          UNIQUE(user_id,kind,entity_id));
        CREATE INDEX IF NOT EXISTS idx_sync_owner ON sync_changes(user_id,seq);`); err != nil {
		return err
	}
	for _, table := range syncTables {
		for _, t := range []struct {
			event, row string
			deleted    int
		}{{"INSERT", "NEW", 0}, {"UPDATE", "NEW", 0}, {"DELETE", "OLD", 1}} {
			if err := db.ExecBatch(fmt.Sprintf(`CREATE TRIGGER IF NOT EXISTS sync_%[1]s_%[2]s AFTER %[2]s ON %[1]s
              WHEN %[3]s.user_id IS NOT NULL BEGIN
              INSERT OR REPLACE INTO sync_changes(user_id,kind,entity_id,deleted) VALUES(%[3]s.user_id,'%[1]s',%[3]s.id,%[4]d); END;`, table, t.event, t.row, t.deleted)); err != nil {
				return err
			}
		}
		if fresh {
			if err := db.ExecBatch(fmt.Sprintf("INSERT INTO sync_changes(user_id,kind,entity_id) SELECT user_id,'%s',id FROM %s WHERE user_id IS NOT NULL;", table, table)); err != nil {
				return err
			}
		}
	}
	// Receipts expire (`syncPrune`); those written before they had a date get theirs from the upgrade.
	has, err := hasColumn(db, "sync_receipts", "at")
	if err != nil {
		return err
	}
	if !has {
		if _, err := db.Exec("ALTER TABLE sync_receipts ADD COLUMN at INTEGER NOT NULL DEFAULT 0"); err != nil {
			return err
		}
		if _, err := db.Exec("UPDATE sync_receipts SET at=?", accountsNow()); err != nil {
			return err
		}
	}
	// Receipts are part of the database too; canonicalize only context fields, never user text. Payloads are digests
	// since receipts were made compact: only the older ones are JSON.
	if err := db.ExecBatch(`CREATE INDEX IF NOT EXISTS idx_sync_receipts_at ON sync_receipts(at);
        UPDATE sync_receipts SET payload=json_set(payload,'$.body.scrambleType','normal')
        WHERE CASE WHEN json_valid(payload) THEN json_extract(payload,'$.body.scrambleType') END IN ('competition','random-moves');
        UPDATE sync_receipts SET result=json_set(result,'$.scramble_type','normal')
        WHERE json_extract(result,'$.scramble_type') IN ('competition','random-moves');`); err != nil {
		return err
	}
	return db.ExecBatch("COMMIT;")
}

// syncCursor: latest change sequence owned by a user; devices compare it with their local cursor.
func syncCursor(db *Conn, uid string) (int64, error) {
	row, err := dbOne(db, "SELECT coalesce(max(seq),0) AS seq FROM sync_changes WHERE user_id=?", uid)
	if err != nil {
		return 0, err
	}
	seq, _ := asInt(idx(row, "seq"))
	return seq, nil
}

// parseJSONText reads a JSON column; a malformed one is an internal error.
func parseJSONText(v any, fallback string) (any, error) {
	text, ok := asStr(v)
	if !ok {
		text = fallback
	}
	value, err := decodeJSON([]byte(text))
	if err != nil {
		return nil, internal(err)
	}
	return value, nil
}

// syncRows: the most changes of a page, and of a packed one (pack.go): at a sixth of the weight, a year of solves
// comes in two round trips rather than twenty.
const syncRows, syncPackedRows = 500, 5000

func syncPull(db *Conn, uid string, after int64, learningGroups bool, journey bool) (M, error) {
	return syncPage(db, uid, after, syncRows, learningGroups, journey)
}

func syncPage(db *Conn, uid string, after int64, limit int, learningGroups bool, journey bool) (M, error) {
	rows, err := dbAll(db, "SELECT * FROM sync_changes WHERE user_id=? AND seq>? ORDER BY seq LIMIT ?", uid, after, limit)
	if err != nil {
		return nil, err
	}
	cursor := after
	if len(rows) > 0 {
		if seq, ok := asInt(rows[len(rows)-1]["seq"]); ok {
			cursor = seq
		}
	}
	more := len(rows) == limit
	// At most one indexed lookup per entity kind, rather than a query per change.
	// JSON binds the bounded page's IDs without generating hundreds of SQL variants.
	type key struct {
		table string
		id    int64
	}
	entities := map[key]M{}
	for _, table := range syncTables {
		if (table == "learning_group_orders" && !learningGroups) || (table == "personal_entries" && !journey) {
			continue
		}
		ids := []string{}
		for _, row := range rows {
			if eqStr(row["kind"], table) && eqInt(row["deleted"], 0) {
				if id, ok := asInt(row["entity_id"]); ok {
					ids = append(ids, strconv.FormatInt(id, 10))
				}
			}
		}
		if len(ids) == 0 {
			continue
		}
		values, err := dbAll(db, fmt.Sprintf("SELECT * FROM %s WHERE id IN (SELECT value FROM json_each(?1)) AND user_id=?2", table), "["+strings.Join(ids, ",")+"]", uid)
		if err != nil {
			return nil, err
		}
		for _, value := range values {
			id, _ := asInt(value["id"])
			entities[key{table, id}] = value
		}
	}
	changes := make([]any, 0, len(rows))
	for _, row := range rows {
		table := str(row["kind"])
		// Older clients interpret unknown entities as solves. Only opted-in clients receive orders.
		if table == "learning_group_orders" && !learningGroups {
			continue
		}
		if table == "personal_entries" && !journey {
			continue
		}
		id, _ := asInt(row["entity_id"])
		k := key{table, id}
		value, found := entities[k]
		delete(entities, k)
		if found {
			var err error
			switch table {
			case "sessions":
				value["case_ids"], err = parseJSONText(value["case_ids"], "[]")
			case "solves":
				value, err = apiSolveRow(value, nil)
			case "learned_cases":
				value = apiLearnedRow(value)
			case "learning_group_orders":
				value["groups"], err = parseJSONText(value["groups"], "[]")
			case "personal_entries":
				value["value"], err = parseJSONText(value["value"], "null")
			}
			if err != nil {
				return nil, err
			}
		}
		var v any
		if found {
			v = value
		}
		changes = append(changes, M{"kind": table, "id": row["entity_id"], "value": v})
	}
	return M{"changes": changes, "cursor": cursor, "more": more}, nil
}

// syncPacked: the native app's sync, one answer for both ways: the ids of what it just uploaded (`result`, syncPush's; nil
// when it only pulls), then every change since its cursor, its own included.
func syncPacked(db *Conn, uid string, after int64, result any) (any, error) {
	page, err := syncPage(db, uid, after, syncPackedRows, true, true)
	if err != nil {
		return nil, err
	}
	results, _ := asArray(idx(result, "results"))
	ids := make([]int64, len(results))
	for i, r := range results {
		ids[i], _ = asInt(idx(idx(r, "value"), "id"))
	}
	return packPage(ids, page), nil
}

// copyJSON is Value::clone.
func copyJSON(v any) any {
	switch x := v.(type) {
	case M:
		out := make(M, len(x))
		for k, v := range x {
			out[k] = copyJSON(v)
		}
		return out
	case []any:
		out := make([]any, len(x))
		for i, v := range x {
			out[i] = copyJSON(v)
		}
		return out
	}
	return v
}

// syncReceiptDays: how long an upload's receipt answers its retries; a device offline longer resends as new.
const syncReceiptDays = 30

// syncCompact: what a receipt keeps of an operation's answer for its retries: the id a device maps its local row to,
// and a learning order's groups. The rows themselves come back through the change feed.
func syncCompact(value any) any {
	row, ok := value.(M)
	if !ok {
		return nil
	}
	out := M{}
	for _, key := range []string{"id", "track", "groups"} {
		if v, ok := row[key]; ok {
			out[key] = v
		}
	}
	return out
}

// syncPrune forgets expired receipts (hourly, with the request log).
func syncPrune(db *Conn) error {
	_, err := db.Exec("DELETE FROM sync_receipts WHERE at<?", accountsNow()-syncReceiptDays*accountsDayMs)
	return err
}

func syncPush(db *Conn, state *AppState, uid string, caller *ApiCaller, body any) (any, error) {
	operations, ok := asArray(idx(body, "operations"))
	if !ok || len(operations) == 0 || len(operations) > 100 {
		return nil, validation()
	}
	if err := db.ExecBatch("BEGIN IMMEDIATE"); err != nil {
		return nil, err
	}
	result, err := func() (any, error) {
		results := []any{}
		for _, original := range operations {
			op := copyJSON(original)
			if kind, ok := asStr(idx(idx(op, "body"), "scrambleType")); ok {
				idx(op, "body").(M)["scrambleType"] = practiceNormalizeScrambleType(kind)
			}
			operationID, err := apiString(op, "id", 1, 100)
			if err != nil {
				return nil, err
			}
			digest := sha256.Sum256([]byte(encodeJSON(op)))
			payload := hex.EncodeToString(digest[:])
			receipt, err := dbOne(db, "SELECT payload,result FROM sync_receipts WHERE user_id=? AND operation_id=?", uid, operationID)
			if err != nil {
				return nil, err
			}
			if receipt != nil {
				same := eqStr(receipt["payload"], payload)
				// Receipts from before digests kept the whole operation.
				if recorded := str(receipt["payload"]); strings.HasPrefix(recorded, "{") {
					value, err := parseJSONText(recorded, "")
					if err != nil {
						return nil, err
					}
					same = jsonEqual(value, op)
				}
				if !same {
					return nil, apiErr(409, "Operation ID already used with different data")
				}
				value, err := parseJSONText(receipt["result"], "")
				if err != nil {
					return nil, err
				}
				results = append(results, M{"id": operationID, "value": value})
				continue
			}
			method, err := apiString(op, "method", 3, 6)
			if err != nil {
				return nil, err
			}
			path, err := apiString(op, "path", 1, 100)
			if err != nil {
				return nil, err
			}
			solve, session := false, false
			if rest, ok := strings.CutPrefix(path, "solves/"); ok {
				id, err := strconv.ParseUint(rest, 10, 64)
				solve = err == nil && id > 0
			}
			if rest, ok := strings.CutPrefix(path, "sessions/"); ok {
				id, err := strconv.ParseUint(rest, 10, 64)
				session = err == nil && id > 0
			}
			if !((method == "POST" && (path == "sessions" || path == "solves")) ||
				(solve && (method == "PATCH" || method == "DELETE")) ||
				(session && method == "PATCH") ||
				(method == "PUT" && (path == "learned" || path == "learning-group-order" || path == "journey"))) {
				return nil, validation()
			}
			value, err := apiRoute(db, state, method, path, map[string]string{}, idx(op, "body"), caller)
			if err != nil {
				// Deletion wins over a late offline edit from another device.
				if e := toApiError(err); e.Status == 404 && (solve || session) {
					value, err = nil, nil
				} else {
					return nil, e
				}
			}
			if method == "POST" {
				at, err := apiString(op, "createdAt", 24, 24)
				if err != nil {
					return nil, err
				}
				valid, err := dbOne(db, "SELECT strftime('%Y-%m-%dT%H:%M:%fZ',?) AS at", at)
				if err != nil {
					return nil, err
				}
				if valid == nil || !eqStr(valid["at"], at) {
					return nil, validation()
				}
				var id any
				if n, ok := asInt(idx(value, "id")); ok {
					id = n
				}
				if _, err := db.Exec(fmt.Sprintf("UPDATE %s SET created_at=? WHERE id=? AND user_id=?", path), at, id, uid); err != nil {
					return nil, err
				}
				value.(M)["created_at"] = at
			}
			if _, err := db.Exec("INSERT INTO sync_receipts(user_id,operation_id,payload,result,at) VALUES(?,?,?,?,?)", uid, operationID, payload, encodeJSON(syncCompact(value)), accountsNow()); err != nil {
				return nil, err
			}
			results = append(results, M{"id": operationID, "value": value})
		}
		return M{"results": results}, nil
	}()
	if err == nil {
		if err := db.ExecBatch("COMMIT"); err != nil {
			return nil, err
		}
		return result, nil
	}
	if rollback := db.ExecBatch("ROLLBACK"); rollback != nil {
		return nil, rollback
	}
	return nil, err
}
