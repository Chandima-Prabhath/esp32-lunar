// Package portal is the setup page a phone sees when the board has no working
// Wi-Fi settings. This file is plain Go so that it can be tested on a computer.
package portal

import (
	"errors"
	"io"

	"esp32-wifi/ota"
)

const (
	Addr = "192.168.4.1"
	DefaultURL = "http://esp32-lunar.princehans-private.workers.dev"
)

const pageStart = "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">" +
	"<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>esp32-lunar setup</title>" +
	"<style>body{font-family:system-ui,sans-serif;background:#0f1220;color:#eef;margin:0;padding:24px}" +
	"main{max-width:360px;margin:auto}label{display:block;margin:16px 0 6px}" +
	"input,button{box-sizing:border-box;width:100%;padding:12px;border-radius:8px;border:1px solid #445;font-size:16px}" +
	"button{margin-top:24px;background:#6c7bff;color:#fff;border:0}p{color:#aab}.err{color:#ff9a9a}" +
	"</style></head><body><main><h1>esp32-lunar</h1>"

const formMiddle = "<form method=\"post\" action=\"/save\">" +
	"<label for=\"s\">Wi-Fi name (2.4 GHz)</label>" +
	"<input id=\"s\" name=\"ssid\" maxlength=\"32\" required autocapitalize=\"none\" value=\""
const formAfterSSID = "\">" +
	"<label for=\"p\">Wi-Fi password</label>" +
	"<input id=\"p\" name=\"password\" type=\"password\" maxlength=\"64\">" +
	"<p>Leave empty for an open network, or to keep the saved password.</p>" +
	"<button>Save and restart</button></form></main></body></html>"

var (
	errSSID = errors.New("Enter a Wi-Fi name of up to 32 characters.")
	errPassword = errors.New("A Wi-Fi password has 8 to 64 characters.")
	errRequestTooLarge = errors.New("Setup request is too large.")
)

// Serve handles one bounded HTTP request without net/http, bufio, url parsing,
// or heap-backed request/body buffers. It reports true once settings are saved.
func Serve(conn io.ReadWriter, current ota.Config, save func(ota.Config) error) bool {
	var request [1536]byte
	n := 0
	headerEnd := -1
	for headerEnd < 0 && n < 1024 {
		nr, err := conn.Read(request[n:1024])
		n += nr
		if nr > 0 {
			headerEnd = findHeaderEnd(request[:n])
			if headerEnd >= 0 {
				break
			}
		}
		if err != nil || nr == 0 {
			return false
		}
	}
	if headerEnd < 0 {
		return false
	}

	method, path, host, contentLength, hasLength, ok := parseRequestHeaders(request[:headerEnd])
	if !ok {
		return false
	}
	if !hostMatches(host) {
		writeResponse(conn, "302 Found", "Location: http://"+Addr+"/\r\n", []byte("Redirecting."))
		return false
	}
	if !bytesEqual(method, "POST") || !bytesEqual(path, "/save") {
		writeForm(conn, current, "")
		return false
	}
	if !hasLength || contentLength < 0 || contentLength > 512 || headerEnd+contentLength > len(request) {
		writeForm(conn, current, errRequestTooLarge.Error())
		return false
	}
	bodyEnd := headerEnd + contentLength
	for n < bodyEnd {
		nr, err := conn.Read(request[n:bodyEnd])
		n += nr
		if err != nil || nr == 0 {
			return false
		}
	}

	var ssid [32]byte
	var password [64]byte
	ssidLen, passwordLen, ok := parseForm(request[headerEnd:bodyEnd], ssid[:], password[:])
	if !ok || ssidLen == 0 {
		writeForm(conn, current, errSSID.Error())
		return false
	}
	if passwordLen != 0 && (passwordLen < 8 || passwordLen > 64) {
		writeForm(conn, current, errPassword.Error())
		return false
	}

	cfg := ota.Config{SSID: string(ssid[:ssidLen]), Password: string(password[:passwordLen]), URL: current.URL}
	if cfg.Password == "" && cfg.SSID == current.SSID {
		cfg.Password = current.Password
	}
	if cfg.URL == "" {
		cfg.URL = DefaultURL
	}
	if save == nil {
		return false
	}
	if err := save(cfg); err != nil {
		writeForm(conn, current, err.Error())
		return false
	}

	var response [1024]byte
	end := appendString(response[:0], pageStart)
	end = appendString(end, "<p>Saved. The board is restarting and will join your network. You can close this page.</p></main></body></html>")
	writeResponse(conn, "200 OK", "", end)
	return true
}

func findHeaderEnd(b []byte) int {
	for i := 3; i < len(b); i++ {
		if b[i-3] == '\r' && b[i-2] == '\n' && b[i-1] == '\r' && b[i] == '\n' {
			return i + 1
		}
	}
	return -1
}

func parseRequestHeaders(header []byte) (method, path, host []byte, contentLength int, hasLength, ok bool) {
	lineEnd := indexCRLF(header, 0)
	if lineEnd <= 0 {
		return nil, nil, nil, 0, false, false
	}
	line := header[:lineEnd]
	first := indexByte(line, ' ')
	if first <= 0 {
		return nil, nil, nil, 0, false, false
	}
	secondRel := indexByte(line[first+1:], ' ')
	if secondRel <= 0 {
		return nil, nil, nil, 0, false, false
	}
	second := first + 1 + secondRel
	method, path = line[:first], line[first+1:second]
	if len(path) == 0 {
		return nil, nil, nil, 0, false, false
	}

	for pos := lineEnd + 2; pos < len(header); {
		end := indexCRLF(header, pos)
		if end < 0 {
			return nil, nil, nil, 0, false, false
		}
		if end == pos {
			break
		}
		line = header[pos:end]
		colon := indexByte(line, ':')
		if colon > 0 {
			key, value := line[:colon], trimSpace(line[colon+1:])
			switch {
			case equalFoldASCII(key, "Host"):
				host = value
			case equalFoldASCII(key, "Content-Length"):
				if hasLength {
					return nil, nil, nil, 0, false, false
				}
				contentLength, ok = parseDecimal(value)
				if !ok {
					return nil, nil, nil, 0, false, false
				}
				hasLength = true
			}
		}
		pos = end + 2
	}
	return method, path, host, contentLength, hasLength, true
}

func parseForm(body, ssid, password []byte) (ssidLen, passwordLen int, ok bool) {
	seenSSID, seenPassword := false, false
	for len(body) > 0 {
		field := body
		if amp := indexByte(body, '&'); amp >= 0 {
			field = body[:amp]
			body = body[amp+1:]
		} else {
			body = nil
		}
		eq := indexByte(field, '=')
		if eq < 0 {
			continue
		}
		key, value := field[:eq], field[eq+1:]
		switch {
		case bytesEqual(key, "ssid"):
			if seenSSID {
				return 0, 0, false
			}
			seenSSID = true
			ssidLen, ok = decodeFormValue(value, ssid)
		case bytesEqual(key, "password"):
			if seenPassword {
				return 0, 0, false
			}
			seenPassword = true
			passwordLen, ok = decodeFormValue(value, password)
		default:
			continue
		}
		if !ok {
			return 0, 0, false
		}
	}
	return ssidLen, passwordLen, seenSSID
}

func decodeFormValue(src, dst []byte) (int, bool) {
	n := 0
	for i := 0; i < len(src); i++ {
		c := src[i]
		switch c {
		case '+':
			c = ' '
		case '%':
			if i+2 >= len(src) {
				return 0, false
			}
			hi, ok1 := fromHex(src[i+1])
			lo, ok2 := fromHex(src[i+2])
			if !ok1 || !ok2 {
				return 0, false
			}
			c = hi<<4 | lo
			i += 2
		}
		if n == len(dst) || c == 0 {
			return 0, false
		}
		dst[n] = c
		n++
	}
	return n, true
}

func fromHex(c byte) (byte, bool) {
	switch {
	case c >= '0' && c <= '9':
		return c - '0', true
	case c >= 'a' && c <= 'f':
		return c - 'a' + 10, true
	case c >= 'A' && c <= 'F':
		return c - 'A' + 10, true
	default:
		return 0, false
	}
}

func hostMatches(host []byte) bool {
	return bytesEqual(host, Addr) || bytesEqual(host, Addr+":80")
}

func parseDecimal(b []byte) (int, bool) {
	if len(b) == 0 {
		return 0, false
	}
	n := 0
	for _, c := range b {
		if c < '0' || c > '9' || n > (512-int(c-'0'))/10 {
			return 0, false
		}
		n = n*10 + int(c-'0')
	}
	return n, true
}

func indexCRLF(b []byte, start int) int {
	for i := start; i+1 < len(b); i++ {
		if b[i] == '\r' && b[i+1] == '\n' {
			return i
		}
	}
	return -1
}

func indexByte(b []byte, c byte) int {
	for i := range b {
		if b[i] == c {
			return i
		}
	}
	return -1
}

func trimSpace(b []byte) []byte {
	for len(b) > 0 && (b[0] == ' ' || b[0] == '\t') {
		b = b[1:]
	}
	for len(b) > 0 && (b[len(b)-1] == ' ' || b[len(b)-1] == '\t') {
		b = b[:len(b)-1]
	}
	return b
}

func bytesEqual(b []byte, s string) bool {
	if len(b) != len(s) {
		return false
	}
	for i := range b {
		if b[i] != s[i] {
			return false
		}
	}
	return true
}

func equalFoldASCII(b []byte, s string) bool {
	if len(b) != len(s) {
		return false
	}
	for i := range b {
		c := b[i]
		if c >= 'A' && c <= 'Z' {
			c += 'a' - 'A'
		}
		d := s[i]
		if d >= 'A' && d <= 'Z' {
			d += 'a' - 'A'
		}
		if c != d {
			return false
		}
	}
	return true
}

func appendString(dst []byte, s string) []byte { return append(dst, s...) }

func appendEscapedHTML(dst []byte, s string) []byte {
	for i := 0; i < len(s); i++ {
		switch s[i] {
		case '&':
			dst = append(dst, "&amp;"...)
		case '<':
			dst = append(dst, "&lt;"...)
		case '>':
			dst = append(dst, "&gt;"...)
		case '"':
			dst = append(dst, "&quot;"...)
		case '\'':
			dst = append(dst, "&#39;"...)
		default:
			dst = append(dst, s[i])
		}
	}
	return dst
}

func writeForm(w io.Writer, current ota.Config, problem string) {
	var body [1536]byte
	out := body[:0]
	out = appendString(out, pageStart)
	if problem != "" {
		out = appendString(out, "<p class=\"err\">")
		out = appendEscapedHTML(out, problem)
		out = appendString(out, "</p>")
	}
	out = appendString(out, formMiddle)
	out = appendEscapedHTML(out, current.SSID)
	out = appendString(out, formAfterSSID)
	writeResponse(w, "200 OK", "", out)
}

func writeResponse(w io.Writer, status, headers string, body []byte) {
	var response [2048]byte
	out := response[:0]
	out = appendString(out, "HTTP/1.1 ")
	out = appendString(out, status)
	out = appendString(out, "\r\n")
	out = appendString(out, headers)
	out = appendString(out, "Content-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: ")
	out = appendUint(out, len(body))
	out = appendString(out, "\r\nConnection: close\r\n\r\n")
	if len(out)+len(body) > len(response) {
		return
	}
	out = append(out, body...)
	for len(out) > 0 {
		n, err := w.Write(out)
		if err != nil || n <= 0 {
			return
		}
		out = out[n:]
	}
}

func appendUint(dst []byte, n int) []byte {
	if n == 0 {
		return append(dst, '0')
	}
	var digits [10]byte
	i := len(digits)
	for n > 0 {
		i--
		digits[i] = byte(n%10) + '0'
		n /= 10
	}
	return append(dst, digits[i:]...)
}

// dnsReplyInto answers every name with the board's own address without
// allocating. It returns zero for malformed queries or insufficient space.
func dnsReplyInto(q, dst []byte) int {
	if len(q) < 12 || len(q) > len(dst) || q[2]&0xF8 != 0 || q[4] != 0 || q[5] != 1 {
		return 0
	}
	i := 12
	for i < len(q) && q[i] != 0 {
		if q[i] > 63 {
			return 0
		}
		i += int(q[i]) + 1
	}
	end := i + 5
	if end > len(q) {
		return 0
	}
	isA := q[i+1] == 0 && q[i+2] == 1
	extra := 0
	if isA {
		extra = 16
	}
	if end+extra > len(dst) {
		return 0
	}
	copy(dst, q[:end])
	dst[2], dst[3] = 0x84|q[2]&1, 0x00
	for j := 6; j < 12; j++ {
		dst[j] = 0
	}
	if isA {
		dst[7] = 1
		copy(dst[end:], []byte{0xC0, 12, 0, 1, 0, 1, 0, 0, 0, 0, 0, 4, 192, 168, 4, 1})
	}
	return end + extra
}

// dnsReply is retained for host-side compatibility tests. Firmware uses dnsReplyInto.
func dnsReply(q []byte) []byte {
	var reply [512]byte
	n := dnsReplyInto(q, reply[:])
	if n == 0 {
		return nil
	}
	return append([]byte(nil), reply[:n]...)
}
