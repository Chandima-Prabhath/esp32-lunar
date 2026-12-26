//go:build esp32

package portal

import (
	"context"
	"errors"
	"net"
	"net/netip"
	"runtime"
	"time"

	"github.com/soypat/lneto/dhcp/dhcpv4"
	"github.com/soypat/lneto/ipv4"
	"github.com/soypat/lneto/x/xnet"
	"tinygo.org/x/espradio"
	"tinygo.org/x/espradio/netlink"

	"esp32-wifi/ota"
)

const (
	APName     = "esp32-lunar-setup"
	APPassword = "lunarsetup"
)

func Run(current ota.Config, timeout time.Duration) error {
	link := &netlink.Esplink{}
	// This is a single-client setup network, not a general-purpose TCP server.
	// Override the library's generous defaults: 4 KiB TX, 1 KiB RX, four
	// queued segments, and a much larger learned-peer cache.
	link.TCP = netlink.TCPConfig{PoolSize: 1, QueueSize: 1, TxBufSize: 512, RxBufSize: 512}
	addr := netip.MustParseAddr(Addr)
	err := link.NetConnectAP(netlink.APConnectParams{
		APConfig:     espradio.APConfig{SSID: APName, Password: APPassword, Channel: 6},
		StaticAddr:   addr,
		MaxUDPPorts:  2,
		MaxTCPPorts:  1,
		PassivePeers: 4,
	})
	if err != nil {
		return err
	}

	portalHeap("after AP connect")
	dhcp := new(dhcpv4.Server)
	err = dhcp.Configure(dhcpv4.ServerConfig{
		ServerAddr: addr.As4(),
		Gateway:    addr.As4(),
		DNS:        addr.As4(),
		Subnet:     ipv4.PrefixFromNetip(netip.PrefixFrom(addr, 24).Masked()),
	})
	if err != nil {
		return err
	}
	if err := link.StackAsync().RegisterUDP4(dhcp, [4]byte{}, dhcpv4.DefaultClientPort); err != nil {
		return err
	}

	portalHeap("after DHCP")
	stack := link.StackGo()
	udp, err := stack.SocketNetip(context.Background(), "udp4", xnet.AF_INET, xnet.SOCK_DGRAM,
		netip.AddrPortFrom(addr, 53), netip.AddrPort{})
	if err != nil {
		return err
	}
	dns, ok := udp.(net.PacketConn)
	if !ok {
		return errors.New("no UDP socket")
	}
	portalHeap("after DNS socket")
	go func() {
		var query [512]byte
		var reply [512]byte
		for {
			n, from, err := dns.ReadFrom(query[:])
			if err != nil {
				time.Sleep(100 * time.Millisecond)
				continue
			}
			if size := dnsReplyInto(query[:n], reply[:]); size > 0 {
				_, _ = dns.WriteTo(reply[:size], from)
			}
		}
	}()

	tcp, err := stack.SocketNetip(context.Background(), "tcp4", xnet.AF_INET, xnet.SOCK_STREAM,
		netip.AddrPortFrom(addr, 80), netip.AddrPort{})
	if err != nil {
		return err
	}
	listener, ok := tcp.(net.Listener)
	if !ok {
		return errors.New("no TCP listener")
	}

	portalHeap("after TCP listener")
	println("setup: join Wi-Fi", APName, "password", APPassword)
	println("setup: then open http://" + Addr)

	saved := make(chan struct{}, 1)
	portalHeap("before accept task")
	go func() {
		for {
			conn, err := listener.Accept()
			if err != nil {
				time.Sleep(100 * time.Millisecond)
				continue
			}
			conn.SetDeadline(time.Now().Add(8 * time.Second))
			portalHeap("before HTTP request")
			if Serve(conn, current, ota.SaveConfig) {
				saved <- struct{}{}
			}
			conn.Close()
			runtime.GC()
			portalHeap("after HTTP request")
		}
	}()
	portalHeap("after accept task")

	var expired <-chan time.Time
	if timeout > 0 {
		expired = time.After(timeout)
	}
	runtime.GC()
	portalHeap("portal ready")
	select {
	case <-saved:
		time.Sleep(2 * time.Second)
	case <-expired:
	}
	return nil
}

func portalHeap(stage string) {
	var stats runtime.MemStats
	runtime.ReadMemStats(&stats)
	println("PORTAL HEAP", stage, "alloc", stats.Alloc, "sys", stats.HeapSys, "objects", stats.HeapObjects)
}
