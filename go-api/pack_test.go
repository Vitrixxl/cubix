package main

import (
	"bytes"
	"os"
	"testing"
)

// The packed page the native app reads (native/core/src/pack.rs) from this same file: every kind of row and value, a
// deletion, a page that goes on. PACK_FIXTURE=1 writes it again, when the format changes and its number with it.
func TestPackedPageIsTheOneTheAppReads(t *testing.T) {
	const file = "../tests/fixtures/sync-page"
	text, err := os.ReadFile(file + ".json")
	if err != nil {
		t.Fatal(err)
	}
	page, err := decodeJSON(text)
	if err != nil {
		t.Fatal(err)
	}
	got := packPage([]int64{901, 0, 902}, page.(M))
	if os.Getenv("PACK_FIXTURE") != "" {
		if err := os.WriteFile(file+".bin", got, 0o644); err != nil {
			t.Fatal(err)
		}
	}
	want, err := os.ReadFile(file + ".bin")
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(got, want) {
		t.Fatalf("%d bytes, not the %d of the file", len(got), len(want))
	}
}

func BenchmarkPackPage(b *testing.B) {
	text, err := os.ReadFile("../tests/fixtures/sync-page.json")
	if err != nil {
		b.Fatal(err)
	}
	page, _ := decodeJSON(text)
	for b.Loop() {
		packPage(nil, page.(M))
	}
}
