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

func do(req string, current ota.Config, save func(ota.Config) error) (string, bool) {
	c := &conn{Reader: strings.NewReader(req)}
	ok := Serve(c, current, save)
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
	out, _ := do("GET /generate_204 HTTP/1.1\r\nHost: connectivitycheck.gstatic.com\r\n\r\n", ota.Config{}, nil)
	if !strings.HasPrefix(out, "HTTP/1.1 302") || !strings.Contains(out, "Location: http://192.168.4.1/") {
		t.Fatal(out)
	}
}

func TestFormDoesNotLeakPassword(t *testing.T) {
	out, _ := do("GET / HTTP/1.1\r\nHost: 192.168.4.1\r\n\r\n", ota.Config{SSID: "home", Password: "oldpassword"}, nil)
	if !strings.Contains(out, "value=\"home\"") || strings.Contains(out, "oldpassword") ||
		strings.Contains(out, "Update server") || strings.Contains(out, "name=\"url\"") {
		t.Fatal(out)
	}
}

func TestSave(t *testing.T) {
	var got ota.Config
	current := ota.Config{SSID: "home", Password: "oldpassword"}
	save := func(c ota.Config) error { got = c; return nil }
	_, ok := do(post(url.Values{"ssid": {"cafe & co"}, "password": {"s3cret+pass"}}), current, save)
	want := ota.Config{SSID: "cafe & co", Password: "s3cret+pass", URL: DefaultURL}
	if !ok || got != want {
		t.Fatal(ok, got)
	}
	_, ok = do(post(url.Values{"ssid": {"home"}}), current, save)
	if !ok || got.Password != "oldpassword" || got.URL != DefaultURL {
		t.Fatal(ok, got)
	}
	current.URL = "http://custom-relay.example"
	_, ok = do(post(url.Values{"ssid": {"new-home"}, "password": {"newpassword"}}), current, save)
	if !ok || got.URL != current.URL {
		t.Fatal(ok, got)
	}
}

func TestBadInputIsNotSaved(t *testing.T) {
	out, ok := do(post(url.Values{"ssid": {"x"}, "password": {"short"}}), ota.Config{}, nil)
	if ok || !strings.Contains(out, "8 to 64") {
		t.Fatal(out)
	}
}

func TestRequestLimitsAndMalformedEncoding(t *testing.T) {
	for _, body := range []string{"ssid=%", "ssid=one&ssid=two", "ssid=one&password=bad%Q0"} {
		out, saved := do("POST /save HTTP/1.1\r\nHost: 192.168.4.1\r\nContent-Length: "+
			itoa(len(body))+"\r\n\r\n"+body, ota.Config{}, func(ota.Config) error {
			t.Fatal("invalid request was saved")
			return nil
		})
		if saved || !strings.Contains(out, "HTTP/1.1 200 OK") {
			t.Fatal(saved, out)
		}
	}
}

func TestDNS(t *testing.T) {
	q := []byte{0x12, 0x34, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 1, 'a', 2, 'i', 'o', 0, 0, 1, 0, 1}
	var reply [512]byte
	n := dnsReplyInto(q, reply[:])
	if n == 0 || reply[7] != 1 || !bytes.HasSuffix(reply[:n], []byte{192, 168, 4, 1}) {
		t.Fatal(reply[:n])
	}
	q[19] = 28
	n = dnsReplyInto(q, reply[:])
	if n == 0 || reply[7] != 0 {
		t.Fatal(reply[:n])
	}
	for i := range q {
		dnsReplyInto(q[:i], reply[:])
	}
}
