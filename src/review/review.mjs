const get=id=>document.getElementById(id);
const add=(parent,tag,text='',cls='')=>{
  const element=document.createElement(tag);
  element.textContent=text;
  element.className=cls;
  parent.append(element);
  return element;
};
const initial=location.hash.slice(1);
history.replaceState(null,'','/');
if (/^[a-f0-9]{64}$/.test(initial)) sessionStorage.setItem('key',initial);
const key=sessionStorage.getItem('key');
const locked='Open the private target/review.html file created by the running review command to start a session.';
async function api(path,payload){
  if(!key) throw Error(locked);
  const r=await fetch('/api/'+path,{
    headers:{Authorization:'Bearer '+key,'Content-Type':'application/json'},
    ...(payload?{method:'POST',body:JSON.stringify(payload)}:{})
  });
  if(r.status===401) throw Error(locked);
  if(!r.ok) throw Error((await r.text())||'Review request failed.');
  return r.json();
}

let rows=[], selected='', dirty=false, saving=false, request=0;
const idOf=r=>r.version+'/'+r.ordinal;
const title=s=>s.charAt(0).toUpperCase()+s.slice(1);
const triageLabels={attention:'Needs review',standard:'Routine remarks',procedural:'Procedural'};
const filters=[
  ...Object.entries(triageLabels),
  ...['deferred','approved','rejected','withdrawn'].map(status=>[status,title(status)]),
  ['all','All turns']
];
const bucket=r=>r.status==='pending'?r.triage:r.status;
const inView=(r,view)=>view==='all'||bucket(r)===view;
function message(text,ok=false){
  get('notice').className=ok?'success':'';
  get('notice').textContent=text;
}
function discard(){
  return !saving && (!dirty || window.confirm('Discard unsaved review changes?'));
}
window.onbeforeunload=e=>{if(dirty||saving){e.preventDefault();e.returnValue=true;}};
function list(){
  const text=get('search').value.trim().toLowerCase();
  const inFilter=rows.filter(r=>inView(r,get('filter').value));
  const matches=inFilter.filter(r=>[r.speaker,r.page,r.preview,r.date,...(r.topics||[])].join(' ').toLowerCase().includes(text));
  const count=text?matches.length+' of '+inFilter.length:inFilter.length;
  get('count').textContent=count+' '+(inFilter.length===1?'turn':'turns');
  const panel=get('list');
  panel.replaceChildren();
  for(const r of matches){
    const b=add(panel,'button');
    b.value=idOf(r);
    b.setAttribute('aria-pressed',b.value===selected);
    const row=add(b,'div','','row');
    add(row,'b',r.speaker);
    add(row,'small',r.page+' · '+r.ordinal);
    add(b,'p',r.preview);
    for(const topic of r.topics||[])add(b,'span',topic,'tag');
    add(b,'small',r.date+' · '+(triageLabels[bucket(r)]||title(r.status)));
    b.onclick=()=>{if(b.value!==selected && discard()) openTurn(b.value);};
  }
  if(!matches.length) add(panel,'p','No turns match these filters.');
  return matches;
}
function filter(){
  const matches=list();
  if(matches.some(r=>idOf(r)===selected)||saving||dirty)return;
  if(matches.length)openTurn(idOf(matches[0]));
  else {++request;selected=''; get('detail').textContent='Change the filters to choose another turn.';}
}
async function refresh(success=''){
  const n=++request;
  get('reload').disabled=true;
  try{
    const data=await api('queue');
    if(n!==request)return;
    rows=data;
    const f=get('filter'),current=f.value||(rows.some(r=>r.status==='pending'&&r.triage==='attention')?'attention':'all');
    f.replaceChildren();
    for(const [view,label] of filters) {
      const count=rows.filter(r=>inView(r,view)).length;
      f.add(new Option(label+' ('+count+')',view));
    }
    f.value=current;
    message(success,!!success);
    get('layout').hidden=false;
    const matches=list();
    const chosen=matches.find(r=>idOf(r)===selected)||matches[0];
    if(chosen) await openTurn(idOf(chosen),true);
    else {selected='';get('detail').textContent='No turns in this view.';}
  }catch(error){message(error.message);}
  finally{get('reload').disabled=false;}
}
async function openTurn(id,keepMessage=false){
  const n=++request;
  dirty=false;
  selected=id;
  if(!keepMessage) message('');
  for(const b of get('list').querySelectorAll('button')) b.setAttribute('aria-pressed',b.value===id);
  get('detail').textContent='Loading turn…';
  try{
    const item=await api('turn/'+id);
    if(n!==request)return;
    show(item);
  }catch(error){if(n===request){selected='';get('detail').textContent=error.message;}}
}
function show(t){
  get('detail').replaceChildren(get('card').content.cloneNode(true));
  get('identity').textContent='Private · '+t.reviewer;
  get('source').textContent=t.date+' · '+t.page+' · Turn '+t.ordinal;
  get('speaker').textContent=t.speaker;
  get('body').textContent=t.body;
  for(const topic of t.topics||[])add(get('topics'),'span',topic,'tag');
  get('suggestions').hidden=!(t.suggestions||[]).length;
  for(const suggestion of t.suggestions||[]){
    const entry=add(get('suggestion-list'),'div','','revision');
    add(entry,'b',suggestion.target+' · '+suggestion.direction);
    add(entry,'p',suggestion.excerpt);
  }
  get('original').href=t.url+'#:~:text='+encodeURIComponent(t.body.slice(0,110).trim().replace(/\s+\S+$/,'')).replaceAll('-','%2D');
  get('source-info').textContent='Congressional Record · House · Version '+t.version+' · SHA-256 '+t.hash;
  get('triage-label').textContent=triageLabels[t.triage];
  get('triage-reasons').hidden=!t.reasons.length;
  for(const reason of t.reasons)add(get('triage-reasons'),'li',reason);
  for(const turn of t.context){
    add(get('nearby'),'small',(turn.ordinal<t.ordinal?'Before':'After')+' · '+turn.speaker+' · '+turn.page);
    add(get('nearby'),'p',turn.body);
  }
  const previous=t.history[0];
  get('state').textContent=t.status+' · v'+t.revision;
  const select=get('member');
  select.add(new Option('Choose a member',''));
  for(const m of t.members)select.add(new Option(m.name+' · '+m.state+'-'+(m.district||'AL')+' · '+m.id,m.id));
  select.value=previous?.member_id||'';
  const explain=t.members.length===0?'No eligible House member matched. Defer for reconciliation or reject.':
    t.members.length>1?'Multiple members match. Check the source before choosing.':'One surname match for this date. Verify the identity.';
  get('match').textContent=explain;
  get('approve').disabled=!t.members.length;
  function votes(){
    const panel=get('votes');
    panel.replaceChildren();
    const rolls=t.votes[select.value]||[];
    if(!rolls.length)add(panel,'p',select.value?'No votes imported on this date.':'Choose a speaker to see recorded choices.');
    for(const v of rolls){
      const row=add(panel,'div','','vote');
      const ref=add(row,v.source_url?'a':'b','Roll '+v.number);
      if(v.source_url){ref.href=v.source_url;ref.target='_blank';ref.rel='noopener noreferrer';}
      add(row,'span',[v.question,v.measure,v.amendment&&'Amendment '+v.amendment,v.result].filter(Boolean).join(' · '));
      add(row,'b',v.choice);
    }
  }
  votes();
  select.onchange=()=>{votes();get('rolls').open=!!select.value;};
  get('summary').value=previous?.status==='approved'&&previous?.reviewer?.startsWith('Spectrums rules/')?'':previous?.summary||'';
  for(const id of ['member','summary','note','confirm'])get(id).oninput=()=>{
    dirty=true;
    if(id!=='confirm')get('confirm').checked=false;
  };
  get('history-label').textContent='Decision history ('+t.history.length+')';
  for(const h of t.history){
    const entry=add(get('history'),'div','','revision');
    add(entry,'b','v'+h.revision+' · '+title(h.status)+' · '+h.reviewer);
    add(entry,'p',new Date(h.decided_at).toLocaleString(),'note');
    if(h.member_name)add(entry,'p',h.member_name+' · '+h.member_id);
    if(h.summary)add(entry,'p',h.summary);
    if(h.note)add(entry,'p','Private note · '+h.note,'note');
  }
  const published=t.status==='approved';
  get('withdraw').hidden=!published;
  get('defer').hidden=get('reject').hidden=published;
  if(published)get('approve').textContent='Publish revision';
  for(const [id,status] of Object.entries({approve:'approved',reject:'rejected',defer:'deferred',withdraw:'withdrawn'})){
    get(id).onclick=()=>save(t,status);
  }
}
async function save(t,status){
  if(saving)return;
  const payload={status,revision:t.revision,summary:get('summary').value.trim(),
    member_id:get('member').value||null,note:get('note').value.trim(),confirmed:get('confirm').checked};
  const error=get('error');
  if(status==='approved'){
    if(!payload.member_id||!payload.summary||!payload.confirmed){
      error.textContent='Choose the speaker, write a public paraphrase and confirm your source check.';
      return;
    }
    if(!window.confirm('Publish this paraphrase on the selected member’s archive timeline?'))return;
  }else if(!payload.note){error.textContent='Add a private note explaining your decision.';return;}
  if(status==='withdrawn'&&!window.confirm('Remove this paraphrase from the public timeline?'))return;
  saving=true;
  get('layout').inert=true;
  get('reload').disabled=true;
  try{
    await api('turn/'+idOf(t),payload);
    dirty=false;
    await refresh(title(status)+' · '+t.speaker+' · '+t.page+' · Turn '+t.ordinal);
  }catch(e){error.textContent=e.message;}
  finally{saving=false;get('layout').inert=false;get('reload').disabled=false;}
}
get('filter').onchange=filter;
get('search').oninput=filter;
get('reload').onclick=()=>{if(discard())refresh();};
refresh();
