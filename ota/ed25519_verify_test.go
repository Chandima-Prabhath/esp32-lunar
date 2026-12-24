package ota

import (
	"crypto/ed25519"
	"testing"
)

func decodeHex32(t *testing.T, value string) (out [32]byte) {
	t.Helper()
	const hexDigits = "0123456789abcdef"
	if len(value) != 64 { t.Fatal("bad test public key length") }
	for i := 0; i < 32; i++ {
		hi, lo := value[2*i], value[2*i+1]
		nibble := func(c byte) byte {
			for j := 0; j < len(hexDigits); j++ { if hexDigits[j] == c { return byte(j) } }
			t.Fatalf("invalid hex digit %q", c)
			return 0
		}
		out[i] = nibble(hi)<<4 | nibble(lo)
	}
	return
}

func decodeHex64(t *testing.T, value string) (out [64]byte) {
	t.Helper()
	const hexDigits = "0123456789abcdef"
	if len(value) != 128 { t.Fatal("bad test signature length") }
	for i := 0; i < 64; i++ {
		nibble := func(c byte) byte {
			for j := 0; j < len(hexDigits); j++ { if hexDigits[j] == c { return byte(j) } }
			t.Fatalf("invalid hex digit %q", c)
			return 0
		}
		out[i] = nibble(value[2*i])<<4 | nibble(value[2*i+1])
	}
	return
}

func TestVerifyManifestSignatureRFC8032(t *testing.T) {
	// RFC 8032, section 7.1, test 1 (empty message).
	publicKey := decodeHex32(t, "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
	signature := decodeHex64(t, "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155"+
		"5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b")
	if !verifyManifestSignature(&publicKey, nil, &signature) {
		t.Fatal("RFC 8032 valid signature rejected")
	}
	signature[0] ^= 1
	if verifyManifestSignature(&publicKey, nil, &signature) {
		t.Fatal("modified signature accepted")
	}
}

func TestVerifyManifestSignatureMatchesStandardLibrary(t *testing.T) {
	seed := [ed25519.SeedSize]byte{
		1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16,
		17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32,
	}
	privateKey := ed25519.NewKeyFromSeed(seed[:])
	var publicKey [32]byte
	copy(publicKey[:], privateKey[32:])
	message := []byte("esp32-lunar signed release manifest")
	sigBytes := ed25519.Sign(privateKey, message)
	var signature [64]byte
	copy(signature[:], sigBytes)
	if !verifyManifestSignature(&publicKey, message, &signature) {
		t.Fatal("valid standard-library signature rejected")
	}
	if !ed25519.Verify(publicKey[:], message, signature[:]) {
		t.Fatal("test fixture is not accepted by standard library")
	}
	for i := range signature {
		bad := signature
		bad[i] ^= 0x80
		if verifyManifestSignature(&publicKey, message, &bad) {
			t.Fatalf("accepted signature with byte %d modified", i)
		}
	}
}

func TestVerifyManifestSignatureBoundsAndCanonicalScalar(t *testing.T) {
	var publicKey [32]byte
	var signature [64]byte
	if verifyManifestSignature(&publicKey, make([]byte, 257), &signature) {
		t.Fatal("accepted oversized message")
	}
	// S = 2^256-1 is outside the Ed25519 scalar order.
	for i := 32; i < 64; i++ { signature[i] = 0xff }
	if verifyManifestSignature(&publicKey, nil, &signature) {
		t.Fatal("accepted non-canonical scalar")
	}
}

func TestVerifyManifestSignatureDoesNotAllocate(t *testing.T) {
	publicKey := decodeHex32(t, "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
	signature := decodeHex64(t, "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155"+
		"5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b")
	allocs := testing.AllocsPerRun(100, func() {
		if !verifyManifestSignature(&publicKey, nil, &signature) {
			panic("valid signature rejected")
		}
	})
	if allocs != 0 {
		t.Fatalf("verification allocated %.2f objects per call; want zero", allocs)
	}
}
