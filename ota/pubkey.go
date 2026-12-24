package ota

// publicKey verifies releases. "go run ./tools/ota keygen" rewrites this file.
// All zeros means updates are disabled.
var publicKey = [32]byte{}
