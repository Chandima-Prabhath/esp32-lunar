package main

import (
	"fmt"
	"io"
	"net/http"
	"time"

	"tinygo.org/x/drivers/netdev"
	nl "tinygo.org/x/drivers/netlink"
	"tinygo.org/x/espradio/netlink"
)

var (
	// Replace with your actual Wi-Fi credentials
	ssid     = "SLT-Fiber-2.4G"
	password = "20031016"
)

func main() {
	// Wait a moment for the serial monitor to connect
	time.Sleep(2 * time.Second)

	println("Initializing Wi-Fi radio...")

	// Set up the netlink driver
	link := netlink.Esplink{}
	netdev.UseNetdev(&link)

	println("Connecting to", ssid, "...")
	err := link.NetConnect(&nl.ConnectParams{
		Ssid:       ssid,
		Passphrase: password,
	})
	if err != nil {
		failure("Wi-Fi connect failed: " + err.Error())
	}

	println("Connected! Fetching http://tinygo.org/ ...")

	// Standard Go HTTP GET request
	resp, err := http.Get("http://tinygo.org/")
	if err != nil {
		failure("HTTP request failed: " + err.Error())
	}
	defer resp.Body.Close()

	body, err := io.ReadAll(resp.Body)
	if err != nil {
		failure("Read failed: " + err.Error())
	}

	fmt.Printf("✅ Success! Fetched %d bytes\n", len(body))

	// Keep the program alive
	for {
		time.Sleep(5 * time.Second)
		println("Still alive and connected!")
	}
}

func failure(msg string) {
	for {
		println("❌ FATAL:", msg)
		time.Sleep(1 * time.Second)
	}
}
