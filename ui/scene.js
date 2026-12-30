// Кадр старого чёрно-белого фильма: луна, горы, озеро, сакура. Неподвижное рисуется один раз, живое 24 раза в секунду, как в кино.
function scene(c){
  const x=c.getContext('2d'),calm=matchMedia('(prefers-reduced-motion:reduce)').matches;
  let W,H,D,still,front,moon,lake,seen=true,level=0,now=0,rings=[],lastRing=0;
  const seed=s=>()=>(s=s*16807%2147483647)/2147483647;
  const sheet=(w,h,f)=>{const e=document.createElement('canvas');e.width=w*D;e.height=h*D;const g=e.getContext('2d');g.scale(D,D);f(g);return e};
  const petal=(g,r)=>{g.beginPath();g.moveTo(0,r);g.bezierCurveTo(-r*1.1,r*.2,-r*.8,-r,-r*.15,-r*.9);g.lineTo(0,-r*.65);g.lineTo(r*.15,-r*.9);g.bezierCurveTo(r*.8,-r,r*1.1,r*.2,0,r);g.fill()};
  const grain=document.createElement('canvas');grain.width=grain.height=220;
  {const g=grain.getContext('2d'),d=g.createImageData(220,220);for(let i=0;i<d.data.length;i+=4){d.data[i]=d.data[i+1]=d.data[i+2]=Math.random()*255;d.data[i+3]=17}g.putImageData(d,0,0)}
  function ridge(g,y,amp,col,s,fade){
    const r=seed(s),w=[...Array(7)].map((_,i)=>[(.7+r()*.6)*2**(i*.8)*2.2/W,r()*7,amp/2**(i*.95)]);
    g.beginPath();g.moveTo(0,lake);
    for(let a=0;a<=W+4;a+=4){let v=0;for(const [f,p,k] of w)v+=Math.sin(a*f+p)*k;g.lineTo(a,Math.min(lake,y-v))}
    g.lineTo(W,lake);g.closePath();
    const q=g.createLinearGradient(0,y-amp*1.4,0,lake);q.addColorStop(0,col);q.addColorStop(1,fade);g.fillStyle=q;g.fill()}
  function paint(){
    D=Math.min(devicePixelRatio,2);W=innerWidth;H=innerHeight;c.width=W*D;c.height=H*D;lake=Math.round(H*.6);
    moon={x:W/2,y:H*.31,r:Math.min(H*.185,150)};
    still=sheet(W,H,g=>{
      let q=g.createLinearGradient(0,0,0,lake);q.addColorStop(0,'#0c0c0d');q.addColorStop(.55,'#27272a');q.addColorStop(1,'#5b5b5d');g.fillStyle=q;g.fillRect(0,0,W,lake);
      q=g.createRadialGradient(moon.x,moon.y,moon.r*.9,moon.x,moon.y,moon.r*3.2);q.addColorStop(0,'rgba(235,235,230,.3)');q.addColorStop(1,'rgba(235,235,230,0)');g.fillStyle=q;g.fillRect(0,0,W,lake);
      q=g.createRadialGradient(moon.x-moon.r*.3,moon.y-moon.r*.35,moon.r*.1,moon.x,moon.y,moon.r);q.addColorStop(0,'#f1f1ed');q.addColorStop(.8,'#d9d9d5');q.addColorStop(1,'#bdbdb9');g.fillStyle=q;g.beginPath();g.arc(moon.x,moon.y,moon.r,0,7);g.fill();
      const r=seed(77);g.save();g.clip();for(let i=0;i<16;i++){const a=r()*7,d=r()*moon.r,s=moon.r*(.08+r()*.26);const t=g.createRadialGradient(moon.x+Math.cos(a)*d,moon.y+Math.sin(a)*d,0,moon.x+Math.cos(a)*d,moon.y+Math.sin(a)*d,s);t.addColorStop(0,'rgba(120,120,118,.2)');t.addColorStop(1,'rgba(120,120,118,0)');g.fillStyle=t;g.fillRect(0,0,W,H)}g.restore();
      // полосы тумана поперёк луны
      for(const [y,h,a] of [[moon.y+moon.r*.55,9,.34],[moon.y+moon.r*.8,16,.4]]){q=g.createLinearGradient(moon.x-moon.r*2,0,moon.x+moon.r*2,0);q.addColorStop(0,'rgba(60,60,62,0)');q.addColorStop(.5,`rgba(60,60,62,${a})`);q.addColorStop(1,'rgba(60,60,62,0)');g.fillStyle=q;g.beginPath();g.ellipse(moon.x,y,moon.r*2,h,0,0,7);g.fill()}
      ridge(g,H*.5,H*.05,'#4a4a4d','5'*1,'#68686a');ridge(g,H*.545,H*.05,'#303033',91,'#515154');ridge(g,H*.585,H*.03,'#1a1a1c',404,'#323235');
      q=g.createLinearGradient(0,lake,0,H);q.addColorStop(0,'#454548');q.addColorStop(.16,'#222225');q.addColorStop(1,'#0a0a0b');g.fillStyle=q;g.fillRect(0,lake,W,H-lake);
      const u=seed(12);for(let i=0;i<150;i++){const k=u(),y=lake+2+k*k*(H-lake),w=(10+u()*90)*(.4+k*1.5),near=1-Math.min(1,Math.abs((u()-.5)*2));const a=moon.x+(u()-.5)*(i<80?moon.r*(1.1+k*1.4):W*1.2);g.fillStyle=`rgba(225,225,220,${(i<80?.2:.05)*(1-k*.75)*near})`;g.fillRect(a-w/2,y,w,1+k*1.3)}
      q=g.createRadialGradient(W/2,H*.42,H*.35,W/2,H*.5,Math.max(W,H)*.78);q.addColorStop(0,'rgba(0,0,0,0)');q.addColorStop(1,'rgba(0,0,0,.72)');g.fillStyle=q;g.fillRect(0,0,W,H)});
    front=sheet(W,H,g=>{
      const r=seed(29);
      const bloom=(a,b)=>{const s=3+r()*3.6,q=r()*6;for(let i=0;i<5;i++){g.save();g.translate(a,b);g.rotate(q+i*1.2566);g.translate(0,-s);g.fillStyle=`rgba(226,226,223,${.45+r()*.4})`;petal(g,s);g.restore()}};
      const grow=(a,b,t,l,w)=>{if(w<.6)return;let e=a,f=b;g.strokeStyle='#050506';g.lineCap='round';
        for(let i=0;i<6;i++){t+=(r()-.5)*.36;const n=e+Math.cos(t)*l/6,m=f+Math.sin(t)*l/6;g.lineWidth=w*(1-i*.07);g.beginPath();g.moveTo(e,f);g.lineTo(n,m);g.stroke();e=n;f=m;if(w<4.5&&r()<.32)bloom(e,f)}
        grow(e,f,t+.2+r()*.35,l*.76,w*.66);grow(e,f,t-.3-r()*.4,l*.7,w*.58)};
      grow(W+8,H*.13,2.75,Math.min(W*.115,130),9);
      // камыш у края
      g.strokeStyle='#040405';for(let i=0;i<26;i++){const a=(i<17?r()*W*.12:W-r()*W*.09),h=H*(.1+r()*.2),b=(r()-.4)*40;g.lineWidth=1+r()*1.4;g.beginPath();g.moveTo(a,H+4);g.quadraticCurveTo(a,H-h*.6,a+b,H-h);g.stroke();if(r()<.4){g.lineWidth=4.5;g.beginPath();g.moveTo(a+b*.86,H-h*.93);g.lineTo(a+b,H-h);g.stroke()}}});
  }
  const P=[...Array(18)].map(()=>({x:Math.random(),y:Math.random(),r:2.6+Math.random()*3.6,v:.014+Math.random()*.022,a:Math.random()*6}));
  let burst=[];
  function draw(t){
    now+=(level-now)*.3;x.setTransform(D,0,0,D,0,0);x.drawImage(still,0,0,W,H);
    if(now>.01){const g=x.createRadialGradient(moon.x,moon.y,moon.r,moon.x,moon.y,moon.r*(1.5+now*1.3));g.addColorStop(0,`rgba(245,245,240,${.16+now*.4})`);g.addColorStop(1,'rgba(245,245,240,0)');x.fillStyle=g;x.beginPath();x.arc(moon.x,moon.y,moon.r*3,0,7);x.fill();
      if(now>.12&&t-lastRing>420){lastRing=t;rings.push({t,k:Math.min(1,now+.25)})}}
    rings=rings.filter(r=>t-r.t<3000);
    for(const r of rings){const k=(t-r.t)/3000,w=30+k*W*.42;x.strokeStyle=`rgba(236,236,232,${(1-k)**1.6*.5*r.k})`;x.lineWidth=1.3;x.beginPath();x.ellipse(W/2,lake+(H-lake)*.2,w,w*.15,0,0,7);x.stroke()}
    x.drawImage(front,0,0,W,H);
    x.fillStyle='rgba(232,232,229,.62)';
    const one=(a,b,r,s)=>{x.save();x.translate(a,b);x.rotate(s+t/2300);x.scale(1,.4+.6*Math.abs(Math.sin(t/1700+s)));petal(x,r);x.restore()};
    for(const p of P)one(((p.x-t/1000*p.v*.7+1e3)%1.1-.05)*W+Math.sin(t/1400+p.a)*16,((p.y+t/1000*p.v)%1.1-.05)*H,p.r,p.a);
    burst=burst.filter(b=>t-b.t<2600);for(const b of burst){const k=(t-b.t)/2600;x.globalAlpha=1-k;one(b.x+b.u*k*260,b.y+b.w*k*90+k*k*150,b.r,b.a);x.globalAlpha=1}
    x.fillStyle=x.createPattern(grain,'repeat');x.save();const a=Math.random()*220|0,b=Math.random()*220|0;x.translate(-a,-b);x.fillRect(0,0,W+220,H+220);x.restore();
    if(!calm&&Math.random()<.035){x.fillStyle='rgba(255,255,255,.09)';x.fillRect(Math.random()*W,0,1,H)}
  }
  let last=-99;const loop=t=>{if(!seen)return;if(t-last>40){last=t;draw(t)}if(!calm)requestAnimationFrame(loop)};
  paint();onresize=()=>{paint();draw(performance.now())};requestAnimationFrame(loop);
  return{level(v){level=v},seen(v){if(v&&!seen){seen=true;requestAnimationFrame(loop)}else seen=v},
    burst(){const t=performance.now();for(let i=0;i<16;i++)burst.push({t,x:moon.x+(Math.random()-.5)*60,y:moon.y,u:Math.random()*2-1,w:Math.random()*2-1.4,r:3+Math.random()*3,a:Math.random()*6})}};
}
