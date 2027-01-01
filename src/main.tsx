import React, {useEffect, useRef, useState} from 'react';
import {createRoot} from 'react-dom/client';
import {invoke} from '@tauri-apps/api/core';
import {listen} from '@tauri-apps/api/event';
import {getCurrentWindow} from '@tauri-apps/api/window';
import {Activity, ArrowRight, ArrowUp, BriefcaseBusiness, Check, ChevronDown, ChevronRight, Circle, Command, Folder, GitBranch, Globe, GitPullRequest, ListTodo, Maximize2, MessageSquare, Minus, PanelLeft, PanelRight, Plus, Search, Settings2, ShieldCheck, Square, TriangleAlert, Terminal as TerminalIcon, X, Zap} from 'lucide-react';
import './style.css';
import {ProviderSettings} from './ProviderSettings';
import {subscriptions, useProviderAccounts, type Subscription} from './ProviderAccounts';
import {ModelPicker, modelEffort, modelLabel, reasoningLevels, withModelEffort, type Model} from './ModelPicker';
import {Shell, type Theme} from './Shell';
import {ChatWorkspace, type Conversation} from './Chat';
import {ActivityIndicator} from './ActivityIndicator';
import relayMark from './assets/relay-glass.png';
import relayCompact from './assets/relay-compact.svg';

const roles = ['Plan', 'Work', 'Review'] as const;
const allRoles = [...roles, 'Side Chat'];
type Preset = {id: string; name: string; models: Model[]};
type Project = {path: string; name: string};
type Access = 'full' | 'auto-review' | 'manual';
type Approval = {sequence:number; action:string; details:string};
const accessModes: {value:Access; label:string; description:string}[] = [
  {value:'full', label:'Full access', description:'Run permitted repository actions without approval prompts.'},
  {value:'auto-review', label:'Approve for me', description:'Use the Review model to approve proposed edits and GitHub publishing.'},
  {value:'manual', label:'Ask for approval', description:'Show proposed edits and GitHub publishing for you to approve or decline.'},
];
type Message = {role: string; text: string};
type ExecutionMode = 'orchestrated' | 'single';
type WorkSelection = {mode:ExecutionMode; model:Model};
type Task = {id:string; title:string; messages:Message[]; status:string; project?:Project; chatFolder?:Project|null; showFolderNotice?:boolean; path?:string; url?:string; choices?:Project[]; access?:Access; models?:Model[]; policy?:Policy; selection?:WorkSelection; runMode?:ExecutionMode};
type FollowUp = {prompt:string; worktree?:string; history:string};
type Policy = Record<string, string[]>;
type RepoOptions = {preset?:string; overrides?:Record<number, Model>; checks:string; testDependencies?:string; remote:string; publish:boolean; policy:Policy};
type Config = {sources:string[]; presets:Preset[]; repositories:Record<string,RepoOptions>; preset:string; concurrency:number};
type TaskUpdate = {id:string; role:string; text:string; status:string; path?:string; url?:string; approval?:Approval};
const actions:Policy = {'Plan':['read','issue'],'Work':['read','edit','test','push','pull request'],'Review':['read','comment','ready'],'Side Chat':['read']};
const ajax:Model = {provider:'local',model:'Ajax-9B'};
const defaultWorkSelection:WorkSelection = {mode:'orchestrated',model:ajax};
const initial:Config = {sources:[],presets:[{id:'local',name:'Local · Ajax',models:[ajax,ajax,ajax]}],repositories:{},preset:'local',concurrency:2};
const freshRepo:RepoOptions = {checks:'',remote:'',publish:false,policy:actions};
const missingChecks = 'Set a repository test command to start this task.';
const running = (status:string)=>['Finding project','Preparing','Planning','Working','Testing','Reviewing','Awaiting approval'].includes(status);
const folderForTask = (task:Task)=>task.chatFolder===undefined?task.project:task.chatFolder??undefined;
const defaultSidebarSections={projects:true,recent:false,chats:true};

function followUpContext(task:Task,prompt:string,messages:Message[]=task.messages):FollowUp {
  const history=messages.filter(message=>['You','Plan','Review','Relay'].includes(message.role))
    .slice(-12).map(message=>`${message.role}: ${message.text.slice(0,550)}`).join('\n');
  return {prompt,worktree:task.path,history:`Original request: ${task.title.slice(0,550)}\n${history.slice(-3900)}`};
}

function organizeTasks(tasks:Task[],projects:Project[],search:string){
  const query=search.trim().toLowerCase();
  const groups=new Map<string,{project:Project;tasks:Task[]}>();
  const unfiled:Task[]=[];
  const recent:Task[]=[];
  for(const task of tasks){
    const project=folderForTask(task);
    if(query&&!task.title.toLowerCase().includes(query)&&!project?.name.toLowerCase().includes(query))continue;
    if(recent.length<6)recent.push(task);
    if(project){
      let group=groups.get(project.path);
      if(!group){
        group={project,tasks:[]};
        groups.set(project.path,group);
      }
      group.tasks.push(task);
    }else{
      unfiled.push(task);
    }
  }
  const available=query?[]:projects.filter(project=>!groups.has(project.path))
    .sort((a,b)=>a.name.localeCompare(b.name));
  const sortedGroups=[...groups.values()].sort((a,b)=>a.project.name.localeCompare(b.project.name));
  return {groups:sortedGroups,unfiled,available,recent};
}

const uid = ()=>crypto.randomUUID();
function useStored<T,>(key:string,initial:T) {
  const [value,set] = useState<T>(()=>{try {return JSON.parse(localStorage.getItem(key)||'null')??initial;}catch{return initial;}});
  useEffect(()=>{localStorage.setItem(key,JSON.stringify(value));},[key,value]);
  return [value,set] as const;
}

type ThemePreference = Theme | 'system';
const colorPreference = '(prefers-color-scheme: dark)';
function resolveTheme(preference:ThemePreference):Theme {
  return preference === 'system' ? (window.matchMedia(colorPreference).matches ? 'dark' : 'light') : preference;
}

function useTheme() {
  const [preference,setPreference] = useStored<ThemePreference>('relay-theme-v1','dark');
  const [systemTheme,setSystemTheme] = useState<Theme>(()=>resolveTheme('system'));
  useEffect(()=>{
    const media = window.matchMedia(colorPreference);
    const update = ()=>setSystemTheme(media.matches ? 'dark' : 'light');
    media.addEventListener('change',update);
    update();
    return ()=>media.removeEventListener('change',update);
  },[]);
  const theme = preference === 'system' ? systemTheme : preference;
  React.useLayoutEffect(()=>{
    document.documentElement.dataset.theme = theme;
    document.querySelector('meta[name="theme-color"]')?.setAttribute('content',theme === 'light' ? '#f7f8fa' : '#26272b');
  },[theme]);
  useEffect(()=>{
    if ('__TAURI_INTERNALS__' in window) {
      void getCurrentWindow().setTheme(preference === 'system' ? null : preference).catch(()=>{});
    }
  },[preference]);
  return {preference,setPreference,theme};
}

type ToolTab={id:string;type:'side'|'terminal'|'login'|'provider';task?:string;provider?:Subscription;usage?:boolean};
function App() {
  const {preference,setPreference,theme}=useTheme();
  const providerAccounts = useProviderAccounts();
  const providerChecks = providerAccounts.checks;
  const [config,setConfig]=useStored('relay-config-v1',initial);
  const [tasks,setTasks]=useStored<Task[]>('relay-tasks-v1',[]);
  const [mode,setMode]=useStored<'chat'|'work'>('relay-mode-v1','work');
  const [chatThreads,setChatThreads]=useStored<Conversation[]>('relay-chat-v1',[]);
  const [chatModel,setChatModel]=useStored<Model>('relay-chat-model-v1',ajax);
  const [chatActive,setChatActive]=useState<string>();
  const [chatReset,setChatReset]=useState(0);
  const workMode=mode==='work';
  const chatThread=chatThreads.find(item=>item.id===chatActive);
  const [side,setSide]=useStored<Record<string,Message[]>>('relay-side-v1',{});
  const [active,setActive]=useState<string>();
  const [draft,setDraft]=useState('');
  const [sideDraft,setSideDraft]=useState('');
  const [sideBusy,setSideBusy]=useState(false);
  const [right,setRight]=useState(true);
  const showInspector=workMode&&right;
  const [left,setLeft]=useState(true);
  const [tool,setTool]=useState('summary');
  const [tabs,setTabs]=useState<ToolTab[]>([]);
  const [settings,setSettings]=useState(false);
  const [settingsTab,setSettingsTab]=useState<'general'|'providers'>('general');
  const [settingsProject,setSettingsProject]=useState('');
  const [root,setRoot]=useState('');
  const [projects,setProjects]=useState<Project[]>([]);
  const [collapsedProjects,setCollapsedProjects]=useState<Set<string>>(()=>new Set());
  const [sidebarSections,setSidebarSections]=useStored('relay-sidebar-sections-v1',defaultSidebarSections);
  const [manual,setManual]=useState<Project>();
  const [picking,setPicking]=useState(false);
  const [access,setAccess]=useStored<Access>('relay-access-v1','manual');
  const [newWorkSelection,setNewWorkSelection]=useStored<WorkSelection>('relay-work-selection-v1',defaultWorkSelection);
  const [approvals,setApprovals]=useState<Record<string,Approval>>({});
  const [deciding,setDeciding]=useState(false);
  const [search,setSearch]=useState('');
  const [account,setAccount]=useState('');
  const [error,setError]=useState('');
  const [submitting,setSubmitting]=useState(false);
  const [favoriteModels,setFavoriteModels]=useStored<string[]>('relay-model-favorites-v1',[]);
  const bottom=useRef<HTMLDivElement>(null);
  const testCommand=useRef<HTMLInputElement>(null);
  const startingTasks=useRef(new Set<string>());
  const task=tasks.find(item=>item.id===active);
  const taskProject=task?.project;
  const {groups,unfiled,available,recent}=React.useMemo(()=>organizeTasks(tasks,projects,search),[tasks,projects,search]);
  const chatFolder=task?folderForTask(task):undefined;
  const showFolderNotice=task?.showFolderNotice&&chatFolder&&(task.path||task.status==='Complete');
  const folderOptions=React.useMemo(()=>{
    const byPath=new Map(projects.map(project=>[project.path,project]));
    for(const item of tasks){
      if(item.project)byPath.set(item.project.path,item.project);
      const folder=folderForTask(item);
      if(folder)byPath.set(folder.path,folder);
    }
    return [...byPath.values()].sort((a,b)=>a.name.localeCompare(b.name));
  },[projects,tasks]);
  const approval=active?approvals[active]:undefined;
  const selectedPath=task?.project?.path||manual?.path||'';
  const repoOptions=config.repositories[selectedPath]||freshRepo;
  const preset=config.presets.find(item=>item.id===(repoOptions.preset||config.preset))||config.presets[0];
  const taskIsRunning=!!task&&running(task.status);
  const canFollowUp=!!taskProject&&!taskIsRunning;
  const selection=task?(task.selection??defaultWorkSelection):newWorkSelection;
  const single=selection.mode==='single';
  const configuredModels=preset.models.map((model,index)=>repoOptions.overrides?.[index]||model);
  const roleModels=(taskIsRunning&&task.runMode!=='single'?task.models:undefined)??configuredModels;
  const singleModel=(taskIsRunning&&task.runMode==='single'?task.models?.[0]:undefined)??selection.model;
  const singleEfforts=reasoningLevels(singleModel,providerChecks);
  const selectedEffort=singleEfforts.some(([id])=>id===modelEffort(singleModel))?modelEffort(singleModel):'';
  const sideKey=active||'new';
  const sideMessages=side[sideKey]||[];
  const selectedTab=tabs.find(item=>item.id===tool);
  const settingsRepo=config.repositories[settingsProject]||freshRepo;
  const taskAccess=accessModes.find(mode=>mode.value===(task?.access??'manual'));
  const retryAccess=accessModes.find(mode=>mode.value===access);

  function notify(text:string){setError(text);}
  function refreshAccount(){void invoke<string>('github_status').then(setAccount,()=>setAccount(''));}
  useEffect(()=>{
    let alive=true;
    setTasks(items=>items.map(item=>running(item.status)?{...item,status:'Interrupted'}:item));
    const close=listen<TaskUpdate>('run-update',({payload})=>{
      setApprovals(current=>{
        if(payload.approval)return {...current,[payload.id]:payload.approval};
        if(!(payload.id in current))return current;
        const remaining={...current};
        delete remaining[payload.id];
        return remaining;
      });
      setTasks(items=>items.map(item=>item.id===payload.id?{...item,status:payload.status,path:payload.path||item.path,url:payload.url||item.url,messages:[...item.messages,{role:payload.role,text:payload.text}]}:item));
    });
    if (alive) refreshAccount();
    return ()=>{alive=false;void close.then(stop=>stop()).catch(()=>{});};
  },[]);
  useEffect(()=>{
    let alive=true;
    void invoke<{candidates:Project[]}>('discover',{sources:config.sources,query:''}).then(result=>{if(alive)setProjects(result.candidates);},()=>{});
    return ()=>{alive=false;};
  },[config.sources]);
  useEffect(()=>{bottom.current?.scrollIntoView({block:'end'});},[task?.messages.length,task?.status,active,approval?.sequence]);
  useEffect(()=>{
    const onKey=(event:KeyboardEvent)=>{
      if(document.querySelector('[aria-modal="true"]'))return;
      if((event.metaKey||event.ctrlKey)&&event.key.toLowerCase()==='n'){event.preventDefault();if(workMode) newTask(); else newChat();}
      if(event.key==='Escape')setSettings(false);
    };
    window.addEventListener('keydown',onKey);
    return ()=>window.removeEventListener('keydown',onKey);
  },[workMode]);
  const mutateTask=(id:string,modify:(item:Task)=>Task)=>setTasks(items=>items.map(item=>item.id===id?modify(item):item));
  function newChat(){
    setChatActive(undefined);setChatReset(value=>value+1);setSearch('');setError('');
  }
  function newTask(){
    setActive(undefined);setDraft('');setManual(undefined);setTool('summary');setError('');
  }
  function startInProject(project:Project){
    newTask();
    setManual(project);
  }
  function changeWorkSelection(change:Partial<WorkSelection>){
    if(taskIsRunning)return;
    if(task)mutateTask(task.id,item=>({...item,selection:{...(item.selection??defaultWorkSelection),...change}}));
    else setNewWorkSelection(current=>({...current,...change}));
  }
  function toggleProject(path:string){
    setCollapsedProjects(current=>{
      const next=new Set(current);
      if(!next.delete(path))next.add(path);
      return next;
    });
  }
  function sidebarToggle(section:keyof typeof defaultSidebarSections,label:string){
    const open=sidebarSections[section];
    return <button type="button" className="nav-section-toggle" aria-expanded={open} aria-controls={`sidebar-${section}`}
      onClick={()=>setSidebarSections(current=>({...current,[section]:!current[section]}))}>
      {open?<ChevronDown size={14}/>:<ChevronRight size={14}/>}<span>{label}</span>
    </button>;
  }
  function moveChat(item:Task,project:Project|null){
    mutateTask(item.id,current=>({...current,chatFolder:project,showFolderNotice:false}));
    if(project)setCollapsedProjects(current=>new Set([...current].filter(path=>path!==project.path)));
    setSidebarSections(current=>current.projects?current:{...current,projects:true});
    requestAnimationFrame(()=>document.getElementById(`task-link-${item.id}`)?.focus());
  }
  function moveChatControl(item:Task){
    const current=folderForTask(item);
    return <label className="project-select chat-folder-select">
      <select aria-label="Move chat to project" value="" onChange={event=>{
        const path=event.target.value;
        if(path==='no-folder')moveChat(item,null);
        else{
          const project=folderOptions.find(candidate=>candidate.path===path);
          if(project)moveChat(item,project);
        }
      }}>
        <option value="" disabled>Move chat to…</option>
        {current&&<option value="no-folder">No folder</option>}
        {folderOptions.filter(project=>project.path!==current?.path).map(project=><option key={project.path} value={project.path} title={project.path}>{project.name}</option>)}
      </select>
      <ChevronDown size={12} aria-hidden="true"/>
    </label>;
  }
  function taskLinks(items:Task[],inProjects=true){
    return items.map(item=><button type="button" title={item.title} key={item.id} id={inProjects?`task-link-${item.id}`:undefined}
      aria-current={active===item.id?'true':undefined} className={`nav-item ${active===item.id?'selected':''}`}
      onClick={()=>{setActive(item.id);setDraft('');setTool('summary');setError('');}}>
      <span className={`task-dot ${running(item.status)?'live':''}`}/><span>{item.title}</span>
    </button>);
  }
  function addTab(type:ToolTab['type']){
    if(type==='terminal'&&!task?.path){notify('Start a task before opening its worktree terminal.');return;}
    const existing=tabs.find(item=>item.type===type&&item.task===(type==='terminal'?active:undefined));
    if(existing){setTool(existing.id);setRight(true);return;}
    const id=uid();
    setTabs(items=>[...items,{id,type,task:type==='terminal'?active:undefined}]);setTool(id);setRight(true);
  }
  function openProviderSession(provider:Subscription,usage=false){
    const existing=tabs.find(tab=>tab.type==='provider'&&tab.provider===provider&&tab.usage===usage);
    const id=uid();
    setTabs(items=>[...items.filter(tab=>tab.id!==existing?.id),{id,type:'provider',provider,usage}]);
    setSettings(false);
    setMode('work');
    setRight(true);
    setTool(id);
  }
  function closeTab(id:string){
    setTabs(items=>items.filter(tab=>tab.id!==id));if(tool===id)setTool('summary');
  }
  async function pickProject(item?:Task){
    if(picking)return;
    setPicking(true);
    try {
      const project=await invoke<Project|null>('pick_project');
      if(!project)return;
      const addSource=(sources:string[])=>[project.path,...sources.filter(source=>source!==project.path)];
      setConfig(previous=>({...previous,sources:addSource(previous.sources)}));
      setProjects(current=>[project,...current.filter(candidate=>candidate.path!==project.path)]);
      setError('');
      if(item)await launch(item,project,addSource(config.sources));
      else setManual(project);
    }catch(error){notify(String(error));}
    finally{setPicking(false);}
  }

  async function decideApproval(approved:boolean){
    if(!task||!approval||deciding)return;
    setDeciding(true);
    try {
      await invoke('decide_approval',{id:task.id,sequence:approval.sequence,approved});
    }catch(error){notify(String(error));}
    finally{setDeciding(false);}
  }

  async function launch(item:Task,project:Project,sources=config.sources,followUp?:FollowUp){
    if(startingTasks.current.has(item.id))return;
    const options=config.repositories[project.path]||freshRepo;
    if(!options.checks.trim()){
      mutateTask(item.id,t=>({...t,status:'Needs attention',project,choices:undefined,
        messages:t.messages.at(-1)?.text===missingChecks?t.messages:[...t.messages,{role:'Relay',text:missingChecks}]}));
      return;
    }
    const assigned=config.presets.find(p=>p.id===(options.preset||config.preset))||preset;
    const picked=item.selection??defaultWorkSelection;
    const models=picked.mode==='single'?[picked.model]:assigned.models.map((m,i)=>options.overrides?.[i]||m);
    const execution=picked.mode==='single'?{single_model:picked.model}:{models};
    const continuation=followUp?{worktree:followUp.worktree??null,history:followUp.history}:null;
    startingTasks.current.add(item.id);
    mutateTask(item.id,t=>({...t,status:'Preparing',project,access:item.access,models,runMode:picked.mode,selection:picked,policy:options.policy,choices:undefined}));
    try{
      await invoke('start',{request:{
        id:item.id,prompt:followUp?.prompt??item.title,path:project.path,sources,access:item.access??'manual',
        ...execution,follow_up:continuation,policy:options.policy,checks:options.checks,
        test_dependencies:options.testDependencies?.trim()||null,publish:options.publish&&!followUp,allowed_remote:options.remote,
      },concurrency:config.concurrency});
    }catch(error){
      mutateTask(item.id,t=>({...t,status:'Needs attention',messages:[...t.messages,{role:'Relay',text:String(error)}]}));
    }finally{
      startingTasks.current.delete(item.id);
    }
  }
  function retryTask(item:Task,project:Project){
    const userMessages=item.messages.filter(message=>message.role==='You');
    const prompt=userMessages.at(-1)?.text??item.title;
    const followUp=item.path||userMessages.length>1?followUpContext(item,prompt):undefined;
    void launch({...item,access},project,config.sources,followUp);
  }
  async function submit(){
    const prompt=draft.trim();if(!prompt||submitting||picking)return;
    if(single&&!singleModel.model)return;
    if(task){
      if(!taskProject||!canFollowUp||startingTasks.current.has(task.id))return;
      setDraft('');setError('');setSubmitting(true);
      mutateTask(task.id,item=>({...item,messages:[...item.messages,{role:'You',text:prompt}]}));
      try{
        await launch({...task,access,selection},taskProject,config.sources,followUpContext(task,prompt));
      }finally{setSubmitting(false);}
      return;
    }
    const explicit=manual;
    const sources=config.sources;
    const id=uid();
    const item:Task={id,title:prompt,status:explicit?'Preparing':'Finding project',access,selection,showFolderNotice:!explicit,messages:[{role:'You',text:prompt}]};
    setTasks(items=>[item,...items]);setActive(id);setDraft('');setError('');setSubmitting(true);
    try {
      if(explicit){await launch(item,explicit,sources);return;}
      const match=await invoke<{candidates:Project[];selected?:string}>('discover',{sources,query:prompt});
      const project=match.candidates.find(candidate=>candidate.path===match.selected);
      if(project){await launch(item,project,sources);}
      else{mutateTask(id,t=>({...t,status:'Choose project',choices:match.candidates,messages:[...t.messages,{role:'Relay',text:match.candidates.length?'Which repository should handle this task?':'No Git repositories found in the project directories.'}]}));}
    }catch(error){mutateTask(id,t=>({...t,status:'Needs attention',messages:[...t.messages,{role:'Relay',text:String(error)}]}));}
    finally{setSubmitting(false);}
  }
  async function askSide(){
    if(!sideDraft.trim()||sideBusy)return;
    const question=sideDraft.trim();
    const key=sideKey;
    setSideDraft('');setSideBusy(true);
    setSide(record=>({...record,[key]:[...(record[key]||[]),{role:'You',text:question}]}));
    try{
      const answer=await invoke<string>('side_chat',{model:single?singleModel:roleModels[2],prompt:question,history:sideMessages.map(m=>m.role+' '+m.text).join('\n'),taskContext:task?.messages.map(m=>m.role+' '+m.text).join('\n')||'',path:task?.path,policy:task?.policy||repoOptions.policy});
      setSide(record=>({...record,[key]:[...(record[key]||[]),{role:'Side Chat',text:answer}]}));
    }catch(error){notify(String(error));}
    finally{setSideBusy(false);}
  }
  function saveRepo(change:Partial<RepoOptions>){
    if(!settingsProject)return;
    setConfig(previous=>({...previous,repositories:{...previous.repositories,[settingsProject]:{...(previous.repositories[settingsProject]||freshRepo),...change}}}));
  }
  function openTestSettings(project:Project){
    setSettingsProject(project.path);
    setSettingsTab('general');
    setSettings(true);
    requestAnimationFrame(()=>testCommand.current?.focus());
  }
  function changeModel(index:number,model:Model){
    if (selectedPath) {
      setConfig(previous=>{
        const options=previous.repositories[selectedPath]||freshRepo;
        return {...previous,repositories:{...previous.repositories,[selectedPath]:{...options,overrides:{...options.overrides,[index]:model}}}};
      });
    } else {
      setConfig(previous=>({...previous,presets:previous.presets.map(p=>p.id===preset.id?{...p,models:p.models.map((m,i)=>i===index?model:m)}:p)}));
    }
  }
  const pickerProps = {
    accounts:providerAccounts.checks,
    favorites:favoriteModels,
    toggleFavorite:(key:string)=>setFavoriteModels(current=>current.includes(key)?current.filter(item=>item!==key):[...current,key]),
    manageProviders:()=>{setSettingsTab('providers');setSettings(true);},
  };
  const stage=task?.status||'Ready';
  const singleRun=task?task.runMode==='single':single;
  const stages=singleRun?['Work','Checks']:roles;
  const currentStage=stage==='Complete'?stages.length
    :singleRun?(stage==='Working'?0:stage==='Testing'?1:-1)
    :stage==='Planning'?0:stage==='Working'||stage==='Testing'?1:stage==='Reviewing'?2:-1;
  return <div className={`app ${left?'':'left-collapsed'} ${showInspector?'':'right-collapsed'} ${workMode&&task?'work-task-open':''}`}>
    <header className="titlebar" data-tauri-drag-region>
      <div className="brand"><img className="brand-mark" src={relayCompact} width={32} height={32} alt=""/><strong>Relay</strong><span>Workbench</span></div>
      <button className="icon panel-toggle" aria-label="Toggle left sidebar" aria-controls="left-sidebar" aria-expanded={left} title={left?'Hide navigation':'Show navigation'} onClick={()=>setLeft(current=>!current)}><PanelLeft size={17}/></button>
      <div className="title-drag" data-tauri-drag-region/>
      <div className="title-tools">
        {workMode&&task?.url&&<button className="quiet" onClick={()=>void invoke('open_pr',{url:task.url}).catch(e=>notify(String(e)))}><GitPullRequest size={15}/> Open pull request <ArrowRight size={13}/></button>}
        {workMode&&<button className="quiet" onClick={()=>{setSettings(true);refreshAccount();}}><Globe size={16}/><span>{account?'@'+account:'GitHub'}</span></button>}
        {workMode&&<button className="icon panel-toggle" aria-label="Toggle right sidebar" aria-controls="right-sidebar" aria-expanded={right} title={right?'Hide inspector':'Show inspector'} onClick={()=>setRight(current=>!current)}><PanelRight size={17}/></button>}
        {'__TAURI_INTERNALS__' in window&&<div className="window-controls" aria-label="Window controls">
          <button className="window-control" title="Minimize" aria-label="Minimize" onClick={()=>void getCurrentWindow().minimize().catch(e=>notify(String(e)))}><Minus size={14}/></button>
          <button className="window-control" title="Maximize or restore" aria-label="Maximize or restore" onClick={()=>void getCurrentWindow().toggleMaximize().catch(e=>notify(String(e)))}><Maximize2 size={13}/></button>
          <button className="window-control close-window" title="Close window" aria-label="Close window" onClick={()=>void getCurrentWindow().close().catch(e=>notify(String(e)))}><X size={14}/></button>
        </div>}
      </div>
    </header>
    <div className="sidebar-slot navigation-slot" id="left-sidebar" inert={!left}><aside className="navigation" aria-label="Navigation">
      <nav className="relay-modes" aria-label="Relay modes">
        <button className="quiet" aria-pressed={!workMode} onClick={()=>{setMode('chat');setSearch('');setError('');}}><MessageSquare size={15}/> Chat</button>
        <button className="quiet" aria-pressed={workMode} onClick={()=>{setMode('work');setSearch('');setError('');}}><BriefcaseBusiness size={15}/> Work</button>
      </nav>
      <button className="new" onClick={workMode?newTask:newChat}><Plus size={16}/> {workMode?'New task':'New chat'} <span><Command size={10}/> N</span></button>
      <label className="search"><Search size={14}/><input type="search" aria-label={workMode?'Search tasks':'Search chats'} placeholder={workMode?'Search tasks':'Search chats'} value={search} onChange={event=>setSearch(event.target.value)}/></label>
      {workMode?<div className="project-task-list">
        <section>
          <div className="nav-heading collapsible-heading">{sidebarToggle('projects','Projects')}<button className="icon" aria-label="Add project folder" disabled={picking} onClick={()=>void pickProject()}><Plus size={14}/></button></div>
          <div id="sidebar-projects" hidden={!sidebarSections.projects}>
          {groups.map(({project,tasks:groupTasks})=>{
            const expanded=!!search.trim()||!collapsedProjects.has(project.path);
            return <section key={project.path} className="project-group" aria-label={project.name}>
              <div className="project-group-row">
                <button type="button" title={project.path} aria-expanded={expanded} className={`nav-item ${manual?.path===project.path?'selected':''}`} onClick={()=>toggleProject(project.path)}>
                  {expanded?<ChevronDown size={13}/>:<ChevronRight size={13}/>}<Folder size={14}/><span>{project.name}</span>
                </button>
                <button type="button" className="icon project-new-task" aria-label={`New task in ${project.name}`} title={`New task in ${project.name}`} onClick={()=>startInProject(project)}><Plus size={14}/></button>
              </div>
              {expanded&&<div className="project-chats">{taskLinks(groupTasks)}</div>}
            </section>;
          })}
          {!!unfiled.length&&<section aria-label="Chats with no folder">
            <div className="nav-heading no-folder-heading">No folder</div>
            {taskLinks(unfiled)}
          </section>}
          {!!available.length&&<details className="available-projects">
            <summary>Other project folders</summary>
            {available.map(project=><button key={project.path} title={project.path} className={`nav-item ${manual?.path===project.path?'selected':''}`} onClick={()=>startInProject(project)}><Folder size={14}/><span>{project.name}</span></button>)}
          </details>}
          </div>
        </section>
        <section>
          <div className="nav-heading collapsible-heading">{sidebarToggle('recent','Recent tasks')}</div>
          <div id="sidebar-recent" hidden={!sidebarSections.recent}>
            {taskLinks(recent,false)}
            {!recent.length&&!search.trim()&&<p className="nav-empty">No recent tasks</p>}
          </div>
        </section>
        {!!search.trim()&&!recent.length&&<p className="nav-empty">No matching tasks</p>}
      </div>:<>
        {!!chatThreads.length&&<div className="nav-heading history-heading collapsible-heading">{sidebarToggle('chats','Recent chats')}</div>}
        <div id="sidebar-chats" className="history" hidden={!sidebarSections.chats}>{chatThreads.filter(item=>item.title.toLowerCase().includes(search.toLowerCase())).map(item=><button type="button" title={item.title} key={item.id}
          className={`nav-item ${chatActive===item.id?'selected':''}`} onClick={()=>setChatActive(item.id)}><MessageSquare size={14}/><span>{item.title}</span></button>)}</div>
      </>}
      <footer><button className="nav-item" onClick={()=>setSettings(true)}><Settings2 size={16}/><span>Settings</span></button><button className="nav-item usage-link" onClick={()=>{setSettingsTab('providers');setSettings(true);}}><Activity size={16}/><span>View usage</span></button></footer>
    </aside></div>
    <ChatWorkspace visible={!workMode} thread={chatThread} model={chatModel} changeModel={setChatModel} reset={chatReset} picker={pickerProps}
      add={thread=>{setChatThreads(items=>[thread,...items]);setChatActive(thread.id);}}
      append={(id,message)=>setChatThreads(items=>items.map(item=>item.id===id?{...item,messages:[...item.messages,message]}:item))}/>
    <main className="workspace" hidden={!workMode}>
      {task&&<div className="chat-header"><MessageSquare size={15}/><strong>{task.title}</strong>{taskProject&&<span className="project-label" title={taskProject.path}><Folder size={13}/>{taskProject.name}</span>}
        {!showFolderNotice&&(chatFolder||folderOptions.length>0)&&moveChatControl(task)}
        {task.status!=='Finding project'&&running(task.status)&&<button className="quiet" onClick={()=>void invoke('cancel',{id:task.id}).catch(e=>notify(String(e)))}><Square size={13}/> Stop</button>}
      </div>}
      {task&&chatFolder&&showFolderNotice&&<aside key={task.id} className="project-suggestion" aria-label="Project filed">
        <span className="project-suggestion-label" role="status" title={chatFolder.path}><Folder size={16}/> <span>Filed in <strong>{chatFolder.name}</strong></span></span>
        {moveChatControl(task)}
        <button type="button" className="icon" aria-label="Dismiss project notice" title="Dismiss project notice" onClick={()=>mutateTask(task.id,item=>({...item,showFolderNotice:false}))}><X size={16}/></button>
      </aside>}
      {task?<div className="messages">
        <div className="transcript">{task.messages.map((message,index)=><article key={index} className={`message ${message.role==='You'?'user-message':''}`}><div className="message-role">{message.role==='You'?<Circle size={13}/>:<Zap size={13}/>} {message.role}</div><div className="message-body">{message.text}</div></article>)}
        {task.status==='Choose project'&&<div className="choices">
          {task.choices?.map(project=><button className="quiet" key={project.path} disabled={picking} onClick={()=>void launch(task,project)}><Folder size={14}/>{project.name}<small>{project.path}</small><ArrowRight size={14}/></button>)}
          <button className="quiet" disabled={picking} onClick={()=>void pickProject(task)}><Folder size={14}/> Browse for project folder…</button>
        </div>}
        {['Needs attention','Interrupted','Cancelled','Declined'].includes(task.status)&&taskProject&&<div className="choices">
          {!repoOptions.checks.trim()
            ? <button className="quiet" onClick={()=>openTestSettings(taskProject)}><Settings2 size={15}/> Configure repository tests</button>
            : <button className="quiet" onClick={()=>retryTask(task,taskProject)}><ArrowRight size={15}/> Retry · {retryAccess?.label}</button>}
        </div>}
        {approval&&<section className="approval" aria-label={approval.action}>
          <details><summary>Review proposed action</summary><pre>{approval.details}</pre></details>
          <div className="approval-actions">
            <button className="quiet" disabled={deciding} onClick={()=>void decideApproval(false)}>Decline</button>
            <button className="primary" disabled={deciding} onClick={()=>void decideApproval(true)}>Approve</button>
          </div>
        </section>}
        {running(stage)&&stage!=='Awaiting approval'&&<ActivityIndicator label={`${stage}…`}/>}
        <div ref={bottom}/></div>
      </div>:<div className="welcome"><div className="welcome-inner"><img className="hero-mark" src={relayMark} alt=""/><h1>What are we building?</h1><p>Give your AI team a task to plan, build, and review.</p></div></div>}
      <div className={`composer-zone ${task?'docked':''}`}>
        <div className="composer">
          <textarea aria-label={task?'Follow-up':'Describe your task'}
            placeholder={task?'Send a follow-up in this chat…':'Describe a task…'}
            value={draft} onChange={e=>setDraft(e.target.value)}
            onKeyDown={e=>{if(e.key==='Enter'&&!e.shiftKey&&!e.nativeEvent.isComposing){e.preventDefault();void submit();}}}/>
          {single&&<div className="single-model-controls">
            <ModelPicker {...pickerProps} role="Work" model={singleModel} change={model=>changeWorkSelection({model})}
              preferAbove showReasoning={false} disabled={taskIsRunning} triggerClass="composer-model-trigger">
              <Zap size={13}/><span className="composer-model-label">{modelLabel(singleModel,providerChecks)}</span><ChevronDown size={11}/>
            </ModelPicker>
            <label className="project-select">
              <span>Reasoning</span>
              <select aria-label="Reasoning effort" value={selectedEffort??''} disabled={taskIsRunning||!singleEfforts.length}
                onChange={event=>changeWorkSelection({model:withModelEffort(singleModel,event.target.value)})}>
                <option value="">Model default</option>
                {singleEfforts.map(([id,label])=><option key={id} value={id}>{label}</option>)}
              </select>
              <ChevronDown size={12} aria-hidden="true"/>
            </label>
          </div>}
          <div className="composer-tools work-composer-tools">
            {!task&&<label className="project-select">
              <Folder size={15} aria-hidden="true"/>
              <select aria-label="Project" title={manual?.path} value={manual?.path||''} disabled={picking} onChange={e=>{
                const path=e.target.value;
                if(path==='browse')void pickProject();
                else setManual(projects.find(project=>project.path===path));
              }}>
                <option value="">Auto-select project</option>
                <option value="browse">Browse for project folder…</option>
                {manual&&!projects.some(project=>project.path===manual.path)&&<option value={manual.path}>{manual.name}</option>}
                {projects.map(project=><option key={project.path} value={project.path} title={project.path}>{project.name}</option>)}
              </select>
              <ChevronDown size={12} aria-hidden="true"/>
            </label>}
            <label className="project-select">
              <ListTodo size={15} aria-hidden="true"/>
              <select aria-label="Workflow" value={selection.mode} disabled={taskIsRunning}
                onChange={event=>changeWorkSelection({mode:event.target.value as ExecutionMode})}>
                <option value="orchestrated">Orchestrated</option>
                <option value="single">Single model</option>
              </select>
              <ChevronDown size={12} aria-hidden="true"/>
            </label>
            <label className="project-select access-select">
              <ShieldCheck size={14} aria-hidden="true"/>
              <select aria-label={task?'Next run access':'New task access'} value={access}
                title={single&&access==='auto-review'?'Use the selected model to approve proposed actions.':retryAccess?.description}
                onChange={e=>setAccess(e.target.value as Access)}>
                {accessModes.map(mode=><option key={mode.value} value={mode.value}>{task?'Next run · ':''}{mode.label}</option>)}
              </select>
              <ChevronDown size={12} aria-hidden="true"/>
            </label>
            {task&&canFollowUp&&repoOptions.publish&&<small className="local-follow-up">Local follow-up</small>}
            <button className="send" aria-label={task?'Send follow-up':'Send task'}
              disabled={!draft.trim()||submitting||picking||(!!task&&!canFollowUp)||(single&&!singleModel.model)}
              onClick={()=>void submit()}><ArrowUp size={19}/></button>
          </div>
        </div>
        {!task&&!single&&<div className="composer-hint" aria-label="Orchestration models">
          {roles.map((role,index)=><React.Fragment key={role}>
            {index>0&&<ArrowRight size={12} aria-hidden="true"/>}
            <ModelPicker {...pickerProps} role={role} model={roleModels[index]} change={model=>changeModel(index,model)}
              preferAbove shortcut={workMode&&!settings&&index===0} triggerClass="composer-model-trigger">
              <span className="composer-model-role">{role}</span><span className="composer-model-label">{modelLabel(roleModels[index],providerChecks)}</span><ChevronDown size={11}/>
            </ModelPicker>
          </React.Fragment>)}
        </div>}
      </div>
    </main>
    <div className="sidebar-slot inspector-slot" id="right-sidebar" inert={!showInspector}><aside className="inspector" aria-label="Workspace tools">
      <div className="tabs"><button className={tool==='summary'?'current':''} onClick={()=>setTool('summary')}><ListTodo size={14}/> Summary</button>{tabs.map(tab=><div key={tab.id} className={`tab-item ${tool===tab.id?'current':''}`}><button onClick={()=>setTool(tab.id)} title={tab.type==='side'?'Side Chat':tab.provider?subscriptions[tab.provider].name:tab.type==='login'?'GitHub sign-in':'Terminal'}>{tab.type==='side'?<MessageSquare size={14}/>:<TerminalIcon size={14}/>}</button><button aria-label="Close tab" onClick={()=>closeTab(tab.id)}><X size={11}/></button></div>)}<button className={tool==='new'?'current':''} aria-label="New sidebar tab" title="New sidebar tab" onClick={()=>setTool('new')}><Plus size={15}/></button></div>
      {tool==='summary'&&<div className="inspector-body">
        <section className="summary"><div className="section-title">Task summary <span className={`status ${running(stage)?'active-status':''}`}><i/>{stage}</span></div>
          <p className="summary-title">{task?.title||'No active task'}</p>
          <p className="muted">{task?.project?.name||'Your run will appear here.'}</p>
          {task&&<p className="muted" title={taskAccess?.description}>Task access · {taskAccess?.label}</p>}
          <div className="stages">{stages.map((label,index)=><div key={label} className={`stage ${currentStage===index?'on':''}`}>
            {currentStage>index?<Check size={14}/>:currentStage===index?<Activity size={14}/>:<Circle size={12}/>}
            <span>{label}</span>{currentStage===index&&<small>In progress</small>}
          </div>)}</div>
        </section>
        {!single&&<section className="orchestration"><div className="section-title">{task&&!taskIsRunning?'Next run models':'Orchestration'} <button className="icon" title="Manage presets" aria-label="Manage presets" onClick={()=>setSettings(true)}><Settings2 size={15}/></button></div>
          <label className="preset-label">Preset<select aria-label="Orchestration preset" value={preset.id} onChange={e=>{
            const id=e.target.value;
            setConfig(prev=>selectedPath?{...prev,repositories:{...prev.repositories,[selectedPath]:{...(prev.repositories[selectedPath]||freshRepo),preset:id}}}:{...prev,preset:id});
          }} disabled={taskIsRunning}>{config.presets.map(p=><option key={p.id} value={p.id}>{p.name}</option>)}</select></label>
          {roles.map((role,index)=>{
            const model=roleModels[index];
            const effort=reasoningLevels(model,providerChecks).find(([id])=>id===modelEffort(model))?.[1];
            return <div key={role} className="role-config">
              <ModelPicker {...pickerProps} role={role} model={model} change={selected=>changeModel(index,selected)}
                disabled={taskIsRunning} triggerClass="role-button">
                <span className={`role-icon role-${index}`}>{index===0?<ListTodo size={15}/>:index===1?<Zap size={15}/>:<ShieldCheck size={15}/>}</span>
                <span className="role-name"><strong>{role}</strong><small>{modelLabel(model,providerChecks)}{effort&&' · '+effort}</small></span>
                <ChevronDown size={14}/>
              </ModelPicker>
            </div>;
          })}
        </section>}
      </div>}
      {tool==='new'&&<div className="inspector-body tab-launcher"><div className="section-title">New tab</div><button onClick={()=>addTab('side')}><MessageSquare size={20}/><strong>Side Chat</strong><small>Ask about this task</small></button><button onClick={()=>addTab('terminal')}><TerminalIcon size={20}/><strong>Terminal</strong><small>Open a shell in the worktree</small></button></div>}
      {selectedTab?.type==='side'&&<div className="side-chat">
        <div className="section-title">Side Chat <span className="status">Read-only</span></div>
        <div className="side-messages">{sideMessages.length===0&&<p className="muted">Ask a question about the active task.</p>}{sideMessages.map((message,index)=><article className="message" key={index}><div className="message-role">{message.role}</div><div className="message-body">{message.text}</div>{message.role!=='You'&&task&&<button className="quiet" onClick={()=>void invoke('suggest',{id:task.id,text:message.text}).then(()=>mutateTask(task.id,item=>({...item,messages:[...item.messages,{role:'Side Chat suggestion',text:message.text}]})),error=>notify(String(error)))}><ArrowRight size={14}/> Share to main chat</button>}</article>)}</div>
        <textarea aria-label="Side Chat question" value={sideDraft} placeholder="Ask a question…" onChange={e=>setSideDraft(e.target.value)}/><button className="primary" disabled={sideBusy||!sideDraft.trim()} onClick={()=>void askSide()}>{sideBusy?'Thinking…':'Send'}<ArrowRight size={14}/></button>
      </div>}
      {tabs.filter(tab=>tab.type!=='side').map(tab=><div key={tab.id} className="shell-tab" hidden={tool!==tab.id}>
        <div className="section-title">
          {tab.provider ? subscriptions[tab.provider].name+(tab.usage?' usage':' sign-in') : tab.type==='login'?'GitHub sign-in':'Worktree terminal'}
          {tab.provider&&<button className="quiet" onClick={()=>{setSettingsTab('providers');setSettings(true);}}>Providers</button>}
        </div>
        {tab.task&&<p className="muted terminal-path">{tasks.find(item=>item.id===tab.task)?.path}</p>}
        <Shell id={tab.id} task={tab.task} login={tab.type==='login'} active={showInspector&&tool===tab.id} notify={notify} onExit={tab.provider?()=>{}:refreshAccount} theme={theme} provider={tab.provider} usage={tab.usage}/>
      </div>)}
      <div className="inspector-footer"><span><span className="task-dot"/>{tabs.length?tabs.length+' open tab'+(tabs.length>1?'s':''):'Workspace tools'}</span><button className="icon" aria-label="Open Side Chat" title="Side Chat" onClick={()=>addTab('side')}><MessageSquare size={15}/></button><button className="icon" aria-label="Open terminal" title="Terminal" onClick={()=>addTab('terminal')}><TerminalIcon size={16}/></button></div>
    </aside></div>
    <div className="window-layer" onClick={e=>{if(e.target===e.currentTarget)setSettings(false);}}>
      <div className="alert-announcement" role="alert" aria-atomic="true">{error}</div>
      {error&&<div className="alert-pocket">
        <section className="alert-sheet" aria-label="Relay alert">
          <span className="alert-symbol"><TriangleAlert size={23} aria-hidden="true"/></span>
          <div className="alert-copy">
            <h2>Relay alert</h2>
            <p tabIndex={0}>{error}</p>
          </div>
          <div className="alert-actions">
            <button className="primary" aria-label="Dismiss alert" onClick={()=>setError('')}>OK</button>
          </div>
        </section>
      </div>}
      {settings&&<div className="overlay" onClick={e=>{if(e.target===e.currentTarget)setSettings(false);}}>
        <div className="dialog" role="dialog" aria-modal="true" aria-label="Settings">
          <div className="dialog-header"><h2>Settings</h2><button className="icon" aria-label="Close settings" onClick={()=>setSettings(false)}><X size={19}/></button></div>
          <nav className="settings-tabs" aria-label="Settings sections">
            <button className={settingsTab==='general'?'current':''} aria-pressed={settingsTab==='general'} onClick={()=>setSettingsTab('general')}>General</button>
            <button className={settingsTab==='providers'?'current':''} aria-pressed={settingsTab==='providers'} onClick={()=>setSettingsTab('providers')}>Providers</button>
          </nav>
          {settingsTab==='providers' ? <ProviderSettings openSession={openProviderSession} theme={theme} accounts={providerAccounts}/> : <>
          <section>
            <div className="section-title">Appearance</div>
            <label className="theme-field">
              Theme
              <select value={preference} onChange={event=>setPreference(event.target.value as ThemePreference)}>
                <option value="dark">Dark</option>
                <option value="light">Light</option>
                <option value="system">System</option>
              </select>
            </label>
          </section>
          <section><div className="section-title">GitHub</div><div className="field-row"><span>{account?'Connected as @'+account:'Connect your account to publish issues and pull requests.'}</span><button className="quiet" onClick={()=>{setSettings(false);addTab('login');}}><Globe size={15}/> {account?'Switch account':'Sign in with GitHub'}</button></div></section>
          <section><div className="section-title">Project directories</div><div className="field-row"><input aria-label="Directory path" placeholder="/home/you/Projects" value={root} onChange={e=>setRoot(e.target.value)}/><button className="quiet" disabled={!root.trim()} onClick={()=>{setConfig(prev=>({...prev,sources:[...new Set([...prev.sources,root.trim()])]}));setRoot('');}}><Plus size={14}/> Add folder</button></div>
          {config.sources.map(path=><div className="source" key={path}><Folder size={14}/><span>{path}</span><button className="icon" aria-label={'Remove '+path} onClick={()=>{if(manual?.path===path)setManual(undefined);setConfig(prev=>({...prev,sources:prev.sources.filter(source=>source!==path)}));}}><X size={14}/></button></div>)}
          <label className="simple-label">Concurrent tasks<input type="number" min="1" max="8" value={config.concurrency} onChange={e=>setConfig(prev=>({...prev,concurrency:Math.min(8,Math.max(1,Number(e.target.value)||1))}))}/></label></section>
          <section><div className="section-title">Presets <button className="quiet" onClick={()=>{const id=uid();setConfig(prev=>({...prev,preset:id,presets:[...prev.presets,{id,name:'New preset',models:[ajax,ajax,ajax]}]}));}}><Plus size={14}/> New preset</button></div>
            <select aria-label="Select preset to edit" value={config.preset} onChange={e=>setConfig(prev=>({...prev,preset:e.target.value}))}>{config.presets.map(p=><option key={p.id} value={p.id}>{p.name}</option>)}</select>
            {config.presets.filter(p=>p.id===config.preset).map(p=><div key={p.id} className="settings-models">
              <input aria-label="Preset name" value={p.name} onChange={e=>setConfig(prev=>({...prev,presets:prev.presets.map(x=>x.id===p.id?{...x,name:e.target.value}:x)}))}/>
              {roles.map((role,index)=><ModelPicker key={role} {...pickerProps} role={role} model={p.models[index]}
                triggerClass="preset-model-button"
                change={model=>setConfig(prev=>({...prev,presets:prev.presets.map(x=>x.id===p.id?{...x,models:x.models.map((m,i)=>i===index?model:m)}:x)}))}>
                <span>{role}</span><small>{modelLabel(p.models[index],providerChecks)}</small><ChevronDown size={14}/>
              </ModelPicker>)}
            </div>)}
          </section>
          <section><div className="section-title">Repository access</div>
            <select aria-label="Repository to configure" value={settingsProject} onChange={e=>setSettingsProject(e.target.value)}><option value="">Choose repository</option>{settingsProject&&!projects.some(project=>project.path===settingsProject)&&<option value={settingsProject}>{settingsProject}</option>}{projects.map(project=><option key={project.path} value={project.path}>{project.name} · {project.path}</option>)}</select>
            {settingsProject&&<>
              <label className="simple-label">Test command<input ref={testCommand} value={settingsRepo.checks} onChange={e=>saveRepo({checks:e.target.value})} placeholder="Example  python3 -m unittest"/></label>
              <label className="simple-label">Offline test dependencies<input value={settingsRepo.testDependencies||''} onChange={e=>saveRepo({testDependencies:e.target.value})} placeholder="Optional directory mounted read-only at /test-dependencies"/></label>
              <label className="simple-label"><input type="checkbox" checked={settingsRepo.publish} onChange={event=>{
                if(!event.target.checked){saveRepo({publish:false});return;}
                void invoke<string>('origin',{path:settingsProject}).then(remote=>saveRepo({publish:true,remote}),error=>notify(String(error)));
              }}/> Publish to GitHub {settingsRepo.remote&&'· '+settingsRepo.remote}</label>
              {allRoles.map(role=><div className="policy" key={role}><strong>{role}</strong>{actions[role].map(action=><label key={action}><input type="checkbox" checked={settingsRepo.policy[role]?.includes(action)||false} onChange={e=>{
                const enabled=settingsRepo.policy[role]||[];
                saveRepo({policy:{...settingsRepo.policy,[role]:e.target.checked?[...enabled,action]:enabled.filter(a=>a!==action)}});
              }}/>{action}</label>)}</div>)}
            </>}
          </section>
          </>}
        </div>
      </div>}
    </div>
  </div>;
}

createRoot(document.getElementById('root')!).render(<App/>);
