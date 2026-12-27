//! The look: like Swift's documentation, with squircles instead of rounded rectangles in browsers that can
//! draw them (`corner-shape`), and both light and dark.

pub const GLASS: &str = r#"<svg viewBox="0 0 16 16" aria-hidden="true"><circle cx="7" cy="7" r="4.6"/><path d="m10.4 10.4 3.4 3.4"/></svg>"#;
pub const MOON: &str = r#"<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M13.4 9.8A6 6 0 0 1 6.2 2.6a6 6 0 1 0 7.2 7.2z"/></svg>"#;
pub const MENU: &str = r#"<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2.5 4.5h11M2.5 8h11M2.5 11.5h11"/></svg>"#;

pub const CSS: &str = r##":root{
--bg:#fff;--bar:#fffd;--side:#f7f7fa;--card:#f4f4f8;--code:#f7f7fa;--text:#1d1e22;--dim:#5e616b;--line:#dfe0e7;--accent:#0a62cf;--hover:#e9eaf0;--pick:#dcebff;
--k:#ad3da4;--t:#23718c;--f:#326d74;--p:#6c36a9;--s:#c4281a;--n:#272ad8;--c:#63707d;--a:#7a5f00;
--note:#0a62cf;--tip:#17803f;--important:#8a5a00;--warning:#c22f26;color-scheme:light}
@media(prefers-color-scheme:dark){:root:not([data-theme=light]){
--bg:#131418;--bar:#131418dd;--side:#191a1f;--card:#212329;--code:#1b1c22;--text:#e6e7eb;--dim:#9a9da8;--line:#2b2d35;--accent:#5fadff;--hover:#2a2c34;--pick:#1f3f66;
--k:#ff7ab2;--t:#6bdfff;--f:#78c2b3;--p:#b281eb;--s:#ff8170;--n:#d9c97c;--c:#8b98a5;--a:#ffa14f;
--note:#5fadff;--tip:#4cd07d;--important:#ffc94a;--warning:#ff7a72;color-scheme:dark}}
:root[data-theme=dark]{
--bg:#131418;--bar:#131418dd;--side:#191a1f;--card:#212329;--code:#1b1c22;--text:#e6e7eb;--dim:#9a9da8;--line:#2b2d35;--accent:#5fadff;--hover:#2a2c34;--pick:#1f3f66;
--k:#ff7ab2;--t:#6bdfff;--f:#78c2b3;--p:#b281eb;--s:#ff8170;--n:#d9c97c;--c:#8b98a5;--a:#ffa14f;
--note:#5fadff;--tip:#4cd07d;--important:#ffc94a;--warning:#ff7a72;color-scheme:dark}
*{box-sizing:border-box}
html{scroll-padding-top:76px;-webkit-text-size-adjust:100%}
body{margin:0;background:var(--bg);color:var(--text);font:17px/1.55 -apple-system,BlinkMacSystemFont,"SF Pro Text",Inter,"Segoe UI",system-ui,sans-serif}
a{color:var(--accent);text-decoration:none}a:hover{text-decoration:underline}
:focus-visible{outline:3px solid var(--accent);outline-offset:2px}
.skip{position:absolute;left:-999px}.skip:focus{left:12px;top:12px;z-index:9;background:var(--bg);padding:8px 14px}
code,pre,kbd{font-family:"SF Mono",ui-monospace,"JetBrains Mono",Menlo,Consolas,monospace}
.bar{position:sticky;top:0;z-index:3;display:flex;align-items:center;gap:8px;height:56px;padding:0 20px;background:var(--bar);backdrop-filter:saturate(1.8) blur(18px);border-bottom:1px solid var(--line)}
.brand{display:flex;align-items:center;gap:9px;font-weight:650;color:var(--text);margin-right:14px;white-space:nowrap}.brand:hover{text-decoration:none}
.bar nav{display:flex;gap:2px;margin-right:auto}
.bar nav a{padding:5px 12px;border-radius:14px;corner-shape:squircle;color:var(--dim);font-size:15px;white-space:nowrap}
.bar nav a:hover{background:var(--hover);text-decoration:none}.bar nav a[aria-current]{color:var(--text);background:var(--card)}
.bar button{font:inherit;color:var(--dim);background:var(--card);border:0;border-radius:16px;corner-shape:squircle;height:34px;cursor:pointer;display:flex;align-items:center;gap:8px}
.bar button:hover{background:var(--hover);color:var(--text)}
.icon,.find,.brand{flex-shrink:0}.icon{width:34px;justify-content:center;padding:0}.find{padding:0 9px 0 11px;font-size:14px!important;min-width:180px}.find kbd{margin-left:auto;font-size:12px;border:1px solid var(--line);border-radius:7px;corner-shape:squircle;padding:0 6px}
svg{width:16px;height:16px;fill:none;stroke:currentColor;stroke-width:1.5;stroke-linecap:round;stroke-linejoin:round;flex:none}
.menu{display:none!important}
.layout{display:grid;grid-template-columns:280px minmax(0,1fr) 230px;max-width:1500px;margin:0 auto}
.side{position:sticky;top:56px;height:calc(100vh - 56px);overflow:auto;padding:22px 14px 40px;background:var(--side);border-right:1px solid var(--line);font-size:15px}
.side h2{font-size:13px;font-weight:650;color:var(--dim);margin:22px 10px 5px}.side ul,.toc ul{list-style:none;margin:0;padding:0}
.side a{display:block;padding:5px 10px;border-radius:13px;corner-shape:squircle;color:var(--text)}.side a:hover{background:var(--hover);text-decoration:none}
.side a[aria-current]{background:var(--pick);font-weight:600}.side .top{font-weight:600}
main{min-width:0}article{max-width:800px;margin:0 auto;padding:38px 32px 90px}
.eyebrow{color:var(--dim);font-size:19px;margin:0}
h1{font-size:42px;line-height:1.12;letter-spacing:-.02em;margin:2px 0 14px}h2{font-size:29px;letter-spacing:-.012em;line-height:1.2;margin:52px 0 14px;padding-top:26px;border-top:1px solid var(--line)}
h3{font-size:22px;margin:36px 0 10px;line-height:1.25}h4{font-size:18px;margin:28px 0 8px}
.abstract{font-size:21px;line-height:1.45;margin:0 0 30px}
.anchor{opacity:0;margin-left:8px;font-weight:400}h2:hover .anchor,h3:hover .anchor,h4:hover .anchor,.anchor:focus{opacity:1}
article p code,article li code,article td code,.abstract code,.topics code{font-size:.86em;background:var(--card);padding:2px 6px;border-radius:8px;corner-shape:squircle;overflow-wrap:anywhere}
.code{position:relative;margin:20px 0}pre{margin:0;padding:18px 20px;overflow:auto;background:var(--code);border:1px solid var(--line);border-radius:22px;corner-shape:squircle;font-size:14px;line-height:1.55;tab-size:4}
pre i{font-style:normal}.k{color:var(--k);font-weight:600}.t{color:var(--t)}.f{color:var(--f)}.p{color:var(--p)}.s{color:var(--s)}.n{color:var(--n)}.c{color:var(--c)}.a{color:var(--a)}
.copy{position:absolute;top:10px;right:10px;font:13px/1 inherit;font-family:inherit;color:var(--dim);background:var(--card);border:1px solid var(--line);border-radius:12px;corner-shape:squircle;padding:7px 11px;cursor:pointer;opacity:0}
.code:hover .copy,.copy:focus{opacity:1}@media(hover:none){.copy{opacity:1}}
.box{--c:var(--note);margin:22px 0;padding:14px 20px;background:color-mix(in srgb,var(--c) 9%,var(--bg));border:1px solid color-mix(in srgb,var(--c) 38%,var(--bg));border-radius:22px;corner-shape:squircle}
.box p{margin:6px 0}.kind{font-weight:650;color:var(--c)}.tip{--c:var(--tip)}.important{--c:var(--important)}.warning{--c:var(--warning)}
.table{overflow:auto;margin:20px 0;border:1px solid var(--line);border-radius:22px;corner-shape:squircle}table{border-collapse:collapse;width:100%;font-size:15.5px}
th,td{text-align:left;padding:10px 16px;border-bottom:1px solid var(--line);vertical-align:top}th{background:var(--card);font-weight:600}tr:last-child td{border-bottom:0}
.topics{display:grid;grid-template-columns:200px 1fr;gap:20px;border-top:1px solid var(--line);padding:22px 0}.topics h3{margin:0;font-size:20px}.topics p{margin:0 0 16px;color:var(--dim)}.topics p a{font-size:18px}
#topics{border:0;margin-bottom:6px}
.turn{display:flex;gap:14px;margin-top:64px}.turn a{flex:1;padding:14px 20px;border:1px solid var(--line);border-radius:22px;corner-shape:squircle;font-weight:600}.turn a:hover{background:var(--card);text-decoration:none}
.turn small{display:block;color:var(--dim);font-weight:400}.next{text-align:right}
.toc{position:sticky;top:56px;align-self:start;max-height:calc(100vh - 56px);overflow:auto;padding:44px 20px;font-size:14px}.toc h2{all:unset;display:block;font-weight:650;margin-bottom:8px}.toc a{display:block;padding:3px 0;color:var(--dim)}.toc .l3{padding-left:14px}
.toc a.on{color:var(--accent)}
.front{max-width:1060px;margin:0 auto;padding:60px 24px 90px}.hero{text-align:center;max-width:720px;margin:0 auto 64px}.hero h1{font-size:58px;margin:10px 0}.hero p{font-size:21px;color:var(--dim)}
.button{display:inline-block;background:var(--accent);color:var(--bg);font-weight:600;font-size:18px;padding:11px 26px;border-radius:22px;corner-shape:squircle}.button:hover{text-decoration:none;filter:brightness(1.1)}
.cards{display:grid;grid-template-columns:repeat(auto-fit,minmax(300px,1fr));gap:22px}.card{background:var(--card);border-radius:38px;corner-shape:squircle;padding:30px 34px}.card h2{all:unset;font-size:26px;font-weight:700}.card p{color:var(--dim);margin:8px 0 14px}
.card ul{list-style:none;margin:0;padding:0}.card li{padding:4px 0}
.search{width:min(640px,calc(100vw - 32px));margin:12vh auto 0;padding:0;border:1px solid var(--line);border-radius:30px;corner-shape:squircle;background:var(--bg);color:var(--text);box-shadow:0 24px 80px #0007}
.search::backdrop{background:#0006}.search label{display:flex;align-items:center;gap:12px;padding:16px 20px;color:var(--dim)}.search input{all:unset;flex:1;font-size:19px;color:var(--text)}
.search ul{list-style:none;margin:0;padding:0 8px;max-height:52vh;overflow:auto}.search li:last-child{margin-bottom:8px}.search li a{display:block;padding:9px 14px;border-radius:18px;corner-shape:squircle;color:var(--text)}.search li a:hover,.search .on a{background:var(--pick);text-decoration:none}
.search small{display:block;color:var(--dim);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
@media(max-width:1180px){.layout{grid-template-columns:260px minmax(0,1fr)}.toc{display:none}}
@media(max-width:820px){body{font-size:16px}.menu{display:flex!important}.layout{display:block}.side{display:none;position:fixed;inset:56px 0 0;height:auto;z-index:2;border:0}.open .side{display:block}
.bar{padding:0 12px;gap:6px}.brand{margin-right:auto;font-size:0;gap:0}.bar nav{margin:0}.bar nav a{padding:5px 6px;font-size:13px}.find{min-width:0}.find span,.find kbd{display:none}article{padding:26px 18px 70px}h1{font-size:33px}h2{font-size:25px}.topics{grid-template-columns:1fr;gap:10px}.hero h1{font-size:42px}}
@media print{.bar,.side,.toc,.turn,.copy{display:none}.layout{display:block}}
"##;

pub const JS: &str = r##"const $=(s,e=document)=>e.querySelector(s),$$=(s,e=document)=>[...e.querySelectorAll(s)],root=document.documentElement,up=root.dataset.up;
const store=(k,v)=>{try{localStorage[k]=v}catch{}};
$('.theme').onclick=()=>{const dark=root.dataset.theme?root.dataset.theme==='dark':matchMedia('(prefers-color-scheme:dark)').matches;store('theme',root.dataset.theme=dark?'light':'dark')};
$('.menu').onclick=e=>e.currentTarget.setAttribute('aria-expanded',document.body.classList.toggle('open'));
if(!$('.side'))$('.menu').remove();
$('.side [aria-current]')?.scrollIntoView({block:'nearest'});
$$('.copy').forEach(b=>b.onclick=async()=>{await navigator.clipboard.writeText(b.parentNode.querySelector('code').textContent);b.textContent='Copied';setTimeout(()=>b.textContent='Copy',1500)});

const toc=new Map($$('.toc a').map(a=>[a.hash.slice(1),a]));
if(toc.size){const heads=$$('h2[id],h3[id]');const mark=()=>{let on=heads[0];for(const h of heads)if(h.getBoundingClientRect().top<120)on=h;toc.forEach((a,id)=>a.classList.toggle('on',id===on?.id))};addEventListener('scroll',mark,{passive:true});mark()}

const dialog=$('.search'),input=$('input',dialog),list=$('ul',dialog);let at=0;
const load=()=>window.SEARCH?Promise.resolve():new Promise(done=>{const s=document.createElement('script');s.src=up+'search.js';s.onload=done;document.head.append(s)});
const open=async()=>{if(dialog.open)return;dialog.showModal();input.select();await load();find()};
const find=()=>{const words=input.value.toLowerCase().split(/\s+/).filter(Boolean);list.replaceChildren();at=0;if(!words.length||!window.SEARCH)return;
const hits=[];for(const[page,head,link,text]of SEARCH){let score=0;const p=page.toLowerCase(),h=head.toLowerCase(),t=text.toLowerCase();
for(const w of words){const s=(h.startsWith(w)?12:h.includes(w)?8:0)+(p.includes(w)?4:0)+(t.includes(w)?1:0);if(!s){score=0;break}score+=s}if(score)hits.push([score,page,head,link,text])}
hits.sort((a,b)=>b[0]-a[0]);
for(const[,page,head,link,text]of hits.slice(0,30)){const li=document.createElement('li'),a=document.createElement('a'),small=document.createElement('small');a.href=up+link;a.textContent=head||page;
const i=Math.max(0,text.toLowerCase().indexOf(words[0])-30);small.textContent=(head&&head!==page?page+': ':'')+text.slice(i,i+130);a.append(small);a.onclick=()=>dialog.close();li.append(a);list.append(li)}
if(!hits.length){const li=document.createElement('li');li.textContent='Nothing found';li.style.padding='6px 14px 14px';list.append(li)}pick(0)};
const pick=i=>{const l=$$('li',list);at=Math.max(0,Math.min(i,l.length-1));l.forEach((e,n)=>e.classList.toggle('on',n===at));l[at]?.scrollIntoView({block:'nearest'})};
$('.find').onclick=open;input.oninput=find;dialog.onclick=e=>{if(e.target===dialog)dialog.close()};
input.onkeydown=e=>{if(e.key==='ArrowDown')pick(at+1);else if(e.key==='ArrowUp')pick(at-1);else if(e.key==='Enter')$('.on a',list)?.click();else return;e.preventDefault()};
addEventListener('keydown',e=>{if((e.key==='/'&&!/input|textarea/i.test(e.target.tagName))||(e.key==='k'&&(e.metaKey||e.ctrlKey))){e.preventDefault();open()}});
"##;
