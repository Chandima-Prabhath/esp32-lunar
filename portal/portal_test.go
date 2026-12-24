package portal

import (
	"bytes"
	"io"
	"net/url"
	"strings"
	"testing"

	"esp32-wifi/ota"
)

type conn struct {
	io.Reader
	bytes.Buffer
}

func (c *conn) Read(p []byte) (int, error) { return c.Reader.Read(p) }

func do(req string, save func(ota.Config) error) (string, bool) {
	c := &conn{Reader: strings.NewReader(req)}
	ok := Serve(c, ota.Config{SSID: "home", Password: "oldpassword"}, save)
	return c.Buffer.String(), ok
}

func post(v url.Values) string {
	b := v.Encode()
	return "POST /save HTTP/1.1\r\nHost: 192.168.4.1\r\nContent-Length: " +
		itoa(len(b)) + "\r\n\r\n" + b
}

func itoa(n int) string {
	if n < 10 {
		return string(rune('0' + n))
	}
	return itoa(n/10) + itoa(n%10)
}

func TestProbeIsRedirected(t *testing.T) {
	out, _ := do("GET /generate_204 HTTP/1.1\r\nHost: connectivitycheck.gstatic.com\r\n\r\n", nil)
	if !strings.HasPrefix(out, "HTTP/1.1 302") || !strings.Contains(out, "Location: http://192.168.4.1/") {
		t.Fatal(out)
	}
}

func TestFormDoesNotLeakPassword(t *testing.T) {
	out, _ := do("GET / HTTP/1.1\r\nHost: 192.168.4.1\r\n\r\n", nil)
	if !strings.Contains(out, `value="home"`) || strings.Contains(out, "oldpassword") ||
		strings.Contains(out, "Update server") || strings.Contains(out, `name="url"`) {
		t.Fatal(out)
	}
}

func TestSave(t *testing.T) {
	var got ota.Config
	save := func(c ota.Config) error { got = c; return nil }
	_, ok := do(post(url.Values{"ssid": {"cafe & co"}, "password": {"s3cret+pass"}, "url": {"https://relay.example/"}}), save)
	want := ota.Config{SSID: "cafe & co", Password: "s3cret+pass", URL: "http://relay.example"}
	if !ok || got != want {
		t.Fatal(ok, got)
	}
	_, ok = do(post(url.Values{"ssid": {"home"}}), save)
	if !ok || got.Password != "oldpassword" || got.URL != DefaultURL {
		t.Fatal(ok, got)
	}
	preserved, err := settings(url.Values{"ssid": {"new-home"}, "password": {"newpassword"}}, ota.Config{
		SSID: "home", Password: "oldpassword", URL: "http://custom-relay.example",
	})
	if err != nil || preserved.URL != "http://custom-relay.example" {
		t.Fatal(preserved, err)
	}
}

func TestBadInputIsNotSaved(t *testing.T) {
	out, ok := do(post(url.Values{"ssid": {"x"}, "password": {"short"}}), nil)
	if ok || !strings.Contains(out, "8 to 64") {
		t.Fatal(out)
	}
}

func TestDNS(t *testing.T) {
	q := []byte{0x12, 0x34, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 1, 'a', 2, 'i', 'o', 0, 0, 1, 0, 1}
	r := dnsReply(q)
	if r == nil || r[7] != 1 || !bytes.HasSuffix(r, []byte{192, 168, 4, 1}) {
		t.Fatal(r)
	}
	q[19] = 28 // AAAA: answer with no records
	if r = dnsReply(q); r == nil || r[7] != 0 {
		t.Fatal(r)
	}
	for n := range q {
		dnsReply(q[:n]) // must not panic
	}
}
