// Package portal is the setup page a phone sees when the board has no working
// Wi-Fi settings. This file is plain Go so that it can be tested on a computer.
package portal

import (
	"bufio"
	"errors"
	"html"
	"io"
	"net/http"
	"net/url"
	"strconv"
	"strings"

	"esp32-wifi/ota"
)

const (
	// Addr is the board's address on its own setup network.
	Addr = "192.168.4.1"
	// DefaultURL pre-fills the update server field.
	DefaultURL = "http://esp32-lunar.princehans-private.workers.dev"
)

const page = `<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1"><title>esp32-lunar setup</title>
<style>
body{font-family:system-ui,sans-serif;background:#0f1220;color:#eef;margin:0;padding:24px}
main{max-width:360px;margin:auto}
label{display:block;margin:16px 0 6px}
input,button{box-sizing:border-box;width:100%;padding:12px;border-radius:8px;border:1px solid #445;font-size:16px}
button{margin-top:24px;background:#6c7bff;color:#fff;border:0}
p{color:#aab}.err{color:#ff9a9a}
</style></head><body><main><h1>esp32-lunar</h1>`

func form(c ota.Config, problem string) string {
	if c.URL == "" {
		c.URL = DefaultURL
	}
	if problem != "" {
		problem = `<p class="err">` + html.EscapeString(problem) + `</p>`
	}
	return page + problem + `<form method="post" action="/save">
<label for="s">Wi-Fi name (2.4 GHz)</label>
<input id="s" name="ssid" maxlength="32" required autocapitalize="none" value="` + html.EscapeString(c.SSID) + `">
<label for="p">Wi-Fi password</label>
<input id="p" name="password" type="password" maxlength="64">
<p>Leave empty for an open network, or to keep the saved password.</p>
<label for="u">Update server</label>
<input id="u" name="url" type="url" required value="` + html.EscapeString(c.URL) + `">
<button>Save and restart</button></form></main></body></html>`
}

// settings checks the submitted form against the current settings.
func settings(v url.Values, current ota.Config) (ota.Config, error) {
	c := ota.Config{
		SSID:     v.Get("ssid"),
		Password: v.Get("password"),
		URL:      strings.TrimRight(strings.TrimSpace(v.Get("url")), "/"),
	}
	// The board has no TLS; accept a pasted https address anyway.
	if rest, ok := strings.CutPrefix(c.URL, "https://"); ok {
		c.URL = "http://" + rest
	} else if !strings.Contains(c.URL, "://") && c.URL != "" {
		c.URL = "http://" + c.URL
	}
	if c.Password == "" && c.SSID == current.SSID {
		c.Password = current.Password
	}
	switch {
	case c.SSID == "" || len(c.SSID) > 32:
		return c, errors.New("Enter a Wi-Fi name of up to 32 characters.")
	case c.Password != "" && (len(c.Password) < 8 || len(c.Password) > 64):
		return c, errors.New("A Wi-Fi password has 8 to 64 characters.")
	case !strings.HasPrefix(c.URL, "http://") || len(c.URL) <= len("http://") || len(c.URL) > 200:
		return c, errors.New("Enter the update server address, starting with http://")
	}
	return c, nil
}

// Serve answers one HTTP request. It reports true once new settings are saved.
func Serve(conn io.ReadWriter, current ota.Config, save func(ota.Config) error) bool {
	req, err := http.ReadRequest(bufio.NewReader(io.LimitReader(conn, 8192)))
	if err != nil {
		return false
	}
	// Phones probe other sites to detect a captive portal: send them here.
	if req.Host != Addr {
		respond(conn, "302 Found", "Location: http://"+Addr+"/\r\n", "")
		return false
	}
	if req.Method != http.MethodPost || req.URL.Path != "/save" {
		respond(conn, "200 OK", "", form(current, ""))
		return false
	}
	body, err := io.ReadAll(io.LimitReader(req.Body, 2048))
	if err != nil {
		return false
	}
	v, err := url.ParseQuery(string(body))
	var c ota.Config
	if err == nil {
		c, err = settings(v, current)
	}
	if err == nil {
		err = save(c)
	}
	if err != nil {
		respond(conn, "200 OK", "", form(current, err.Error()))
		return false
	}
	respond(conn, "200 OK", "", page+"<p>Saved. The board is restarting and will join your network. You can close this page.</p></main></body></html>")
	return true
}

func respond(w io.Writer, status, headers, body string) {
	msg := "HTTP/1.1 " + status + "\r\n" + headers +
		"Content-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\n" +
		"Content-Length: " + strconv.Itoa(len(body)) + "\r\nConnection: close\r\n\r\n" + body
	// The radio's send buffer is small, so write in pieces.
	for len(msg) > 0 {
		n, err := io.WriteString(w, msg[:min(len(msg), 1024)])
		if err != nil || n == 0 {
			return
		}
		msg = msg[n:]
	}
}

// dnsReply answers every name with the board's own address, which is what
// makes phones open the setup page. It returns nil for anything but a query.
func dnsReply(q []byte) []byte {
	// Header: ID, flags, then four counts. Accept one question in a query.
	if len(q) < 12 || q[2]&0xF8 != 0 || q[4] != 0 || q[5] != 1 {
		return nil
	}
	i := 12
	for i < len(q) && q[i] != 0 {
		if q[i] > 63 {
			return nil
		}
		i += int(q[i]) + 1
	}
	end := i + 5 // zero byte, type, class
	if end > len(q) {
		return nil
	}
	isA := q[i+1] == 0 && q[i+2] == 1
	r := append([]byte(nil), q[:end]...)
	r[2], r[3] = 0x84|q[2]&1, 0x00 // response, authoritative
	clear(r[6:12])
	if isA {
		r[7] = 1
		r = append(r, 0xC0, 12, 0, 1, 0, 1, 0, 0, 0, 0, 0, 4, 192, 168, 4, 1)
	}
	return r
}
