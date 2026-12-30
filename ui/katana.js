// Клинок и ножны лежат на одной дуге, поэтому меч выходит поворотом вокруг её центра, как настоящий.
// fat: во сколько раз толще (мелкая катана без этого превращается в нитку).
function katana(svg,fat){
  const R=2600,X=330,Y=42,CY=Y+R,NS='http://www.w3.org/2000/svg',id='k'+Math.random().toString(36).slice(2);
  svg.setAttribute('viewBox','0 0 640 84');
  svg.innerHTML=`<defs><linearGradient id="${id}a" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#8b8b8d"/><stop offset=".5" stop-color="#fbfbf9"/><stop offset="1" stop-color="#c4c4c4"/></linearGradient><linearGradient id="${id}b" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#55555a"/><stop offset=".35" stop-color="#19191b"/><stop offset="1" stop-color="#050506"/></linearGradient></defs><g></g><g></g>`;
  const [sw,sa]=svg.querySelectorAll('g'),c=v=>()=>v;
  const at=(s,o)=>[X+(R+o*fat)*Math.sin(s/R),CY-(R+o*fat)*Math.cos(s/R)].map(v=>v.toFixed(2)).join(' ');
  const band=(a,b,top,bot)=>{const n=24,u=[],d=[];for(let i=0;i<=n;i++){const k=i/n,s=a+(b-a)*k;u.push(at(s,top(k)));d.unshift(at(s,-bot(k)))}return'M'+u.concat(d).join('L')+'Z'};
  const add=(p,a)=>{const e=document.createElementNS(NS,'path');for(const k in a)e.setAttribute(k,a[k]);p.append(e);return e};
  add(sw,{d:band(0,262,k=>k<.93?5:5*(1-(k-.93)/.07)**.6,c(5)),fill:`url(#${id}a)`,stroke:'#1a1a1b','stroke-width':.8*fat});
  add(sw,{d:'M'+Array.from({length:80},(_,i)=>at(i*3.1,-1.6+1.1*Math.sin(i*.9)+.5*Math.sin(i*2.3))).join('L'),fill:'none',stroke:'#fff','stroke-width':fat});
  add(sw,{d:band(-132,-4,k=>k<.04?6:7.5,k=>k<.04?6:7.5),fill:'#111112',stroke:'#85858a','stroke-width':fat});
  for(let s=-124,n=13*fat;s+n<-6;s+=n)add(sw,{d:'M'+[at(s,0),at(s+n*.46,5.2),at(s+n*.92,0),at(s+n*.46,-5.2)].join('L')+'Z',fill:'#d9d9d6'});
  add(sw,{d:band(-3-3*fat,-1,c(13),c(13)),fill:'#2b2b2e',stroke:'#d5d5d2','stroke-width':fat});
  add(sw,{d:band(-1,6,c(6.5),c(6.5)),fill:'#c9c9c6'});
  add(sa,{d:band(2,282,k=>k>.97?8.4*(1-(k-.97)/.05):8.4,k=>k>.97?8.4*(1-(k-.97)/.05):8.4),fill:`url(#${id}b)`,stroke:'#8d8d92','stroke-width':fat});
  for(const [a,b] of [[2,10],[58,64],[70,73]])add(sa,{d:band(a,b,c(9),c(9)),fill:'#b9b9b6'});
  const calm=matchMedia('(prefers-reduced-motion:reduce)').matches;
  let want=0,now=0,run=0,open=false;
  const frame=()=>{now+=(want-now)*(calm?1:open?.16:.2);sw.setAttribute('transform',`rotate(${(-now/R*180/Math.PI).toFixed(4)} ${X} ${CY})`);
    run=Math.abs(want-now)>.15?requestAnimationFrame(frame):0};
  const go=v=>{want=v;if(!run)run=requestAnimationFrame(frame)};
  return{draw(){open=true;go(112)},level(x){if(open)go(112+76*Math.min(1,Math.sqrt(x)*2.6))},sheathe(){open=false;go(0)},reset(){now=0}};
}
