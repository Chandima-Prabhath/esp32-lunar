package sha512

import (
	stdsha512 "crypto/sha512"
	"testing"
)

func TestSum512MatchesStandardLibrary(t *testing.T) {
	for _, n := range []int{0, 1, 111, 112, 127, 128, 129, 255, 256, 320, 1024} {
		input := make([]byte, n)
		for i := range input { input[i] = byte(i*31 + n) }
		got, want := Sum512(input), stdsha512.Sum512(input)
		if got != want { t.Fatalf("SHA-512 mismatch for input length %d", n) }
	}
}

func TestSum512DoesNotAllocate(t *testing.T) {
	input := make([]byte, 256)
	allocs := testing.AllocsPerRun(100, func() { _ = Sum512(input) })
	if allocs != 0 { t.Fatalf("Sum512 allocated %.2f objects per call", allocs) }
}
