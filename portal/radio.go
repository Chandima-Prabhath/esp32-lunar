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

// The setup network. It has a password so that the Wi-Fi password you type is
// not sent in the clear. Change it if you like (8 characters or more).
const (
	APName     = "esp32-lunar-setup"
	APPassword = "lunarsetup"
)

// Run opens the setup network and returns after new settings are saved, or
// after timeout if it is not zero. The caller should restart the board.
func Run(current ota.Config, timeout time.Duration) error {
	link := &netlink.Esplink{}
	link.TCP.PoolSize = 1
	addr := netip.MustParseAddr(Addr)
	err := link.NetConnectAP(netlink.APConnectParams{
		APConfig:    espradio.APConfig{SSID: APName, Password: APPassword, Channel: 6},
		StaticAddr:  addr,
		MaxUDPPorts: 2,
		MaxTCPPorts: 1,
	})
	if err != nil {
		return err
	}

	// The library's DHCP server does not advertise DNS, so run our own.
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
	// Bind server sockets to the AP interface address. An unspecified local
	// address is rejected by lneto as ErrZeroSource.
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
		buf := make([]byte, 512)
		for {
			n, from, err := dns.ReadFrom(buf)
			if err != nil {
				time.Sleep(100 * time.Millisecond)
				continue
			}
			if r := dnsReply(buf[:n]); r != nil {
				dns.WriteTo(r, from)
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
			// This portal serves one client at a time; avoid a goroutine per request.
			conn.SetDeadline(time.Now().Add(8 * time.Second))
			if Serve(conn, current, ota.SaveConfig) {
				saved <- struct{}{}
			}
			conn.Close()
		}
	}()
	portalHeap("after accept task")

	var expired <-chan time.Time
	if timeout > 0 {
		expired = time.After(timeout)
	}
	portalHeap("portal ready")
	select {
	case <-saved:
		time.Sleep(2 * time.Second) // let the reply reach the phone
	case <-expired:
	}
	return nil
}

// portalHeap records allocation pressure at each portal initialization boundary.
func portalHeap(stage string) {
	var stats runtime.MemStats
	runtime.ReadMemStats(&stats)
	println("PORTAL HEAP", stage, "alloc", stats.Alloc, "sys", stats.HeapSys, "objects", stats.HeapObjects)
}
