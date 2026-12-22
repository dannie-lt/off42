// A bad network between two pages on one computer: their WebRTC packets pass through this process.
import dgram from 'node:dgram';

/** Browser flags: without them the addresses are hidden behind .local names. */
export const lossyArgs = ['--disable-features=WebRtcHideLocalIpsWithMdns'];

/** loss 0..1, delay in ms one way, rate in bits/s each way, queue in ms. Change the returned object at any time. */
export function badNetwork(options = {}) {
  const net = {loss:0, delay:0, rate:Infinity, queue:600, ...options, sent:0, dropped:0};
  const sides = [{},{}];     // real: the page's own address; face: the socket that stands for it on the other page
  const ready = sides.map(side=>new Promise(done=>{ side.face = dgram.createSocket('udp4'); side.face.bind(0,()=>done()); }));
  sides.forEach((side,i)=>{
    const other = sides[1-i];
    // Packets for "side" arrive at its face, from the other page.
    let free = 0;
    side.face.on('message',(data)=>{
      if (!side.real) return;
      net.sent++;
      const now = performance.now(), start = Math.max(now,free), cost = data.length*8000/net.rate;
      if (Math.random()<net.loss || start-now>net.queue) { net.dropped++; return; }
      free = start+cost;
      const go = () => { try { other.face.send(data,side.real.port,side.real.ip); } catch {} };
      const late = free-now+net.delay;
      if (late<1) go(); else setTimeout(go,late);
    });
  });
  net.attach = async (page,i) => {
    await Promise.all(ready);
    const faces = sides.map(s=>s.face.address().port);
    await page.exposeFunction('com42Own',(ip,port)=>{ sides[i].real ||= {ip,port}; });
    await page.addInitScript(port=>{
      const P = RTCPeerConnection.prototype, add = P.addIceCandidate, remote = P.setRemoteDescription;
      const plain = d => ({type:d.type, sdp:(d.sdp||'').replace(/^a=candidate.*\r\n/gm,'')});
      P.setRemoteDescription = function(d) { return remote.call(this,plain(d)); };
      P.addIceCandidate = function(c) {
        const m = /^candidate:\S+ 1 udp \d+ (\d+\.\d+\.\d+\.\d+) (\d+) typ host/i.exec(c?.candidate||'');
        if (!m || c.sdpMLineIndex) return Promise.resolve();
        return add.call(this,{...c,candidate:c.candidate.replace(m[1]+' '+m[2],m[1]+' '+port)});
      };
      const Real = RTCPeerConnection;
      window.RTCPeerConnection = class extends Real {
        constructor(...a) { super(...a); this.addEventListener('icecandidate',e=>{
          const m = /^candidate:\S+ 1 udp \d+ (\d+\.\d+\.\d+\.\d+) (\d+) typ host/i.exec(e.candidate?.candidate||'');
          if (m && !e.candidate.sdpMLineIndex) com42Own(m[1],+m[2]);
        }); }
      };
    },faces[1-i]);
  };
  net.close = () => sides.forEach(s=>s.face.close());
  return net;
}
