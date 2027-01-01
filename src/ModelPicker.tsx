import {useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode} from 'react';
import {createPortal} from 'react-dom';
import {Check, ChevronRight, Search, Server, Settings2, SlidersHorizontal, Star, X} from 'lucide-react';
import {subscriptions, subscriptionEntries, type AccountModel, type ProviderCheck, type Subscription} from './ProviderAccounts';
import './model-picker.css';

const providers = [
  ['local','llama.cpp'], ['anthropic','Anthropic API'], ['openai','OpenAI API'], ['gemini','Gemini API'],
  ['claude-cli','Claude Code (API key)'], ['codex-cli','Codex CLI (fallback only)'], ['gemini-cli','Gemini CLI (fallback only)'],
];
export type Model = {provider: string; model: string; effort?: string; fallback?: Model};

const effortLevels = [
  ['low','Low'], ['medium','Medium'], ['high','High'], ['xhigh','Extra High'], ['max','Max'],
] as const;
const neonModel = 'gemini-4-neon';
const neonLevels = effortLevels.slice(0,4);

function isNeon(model:Model) {
  return model.provider==='antigravity-subscription' && neonLevels.some(([id])=>model.model===`${neonModel}-${id}`);
}

export function modelEffort(model:Model) {
  return isNeon(model) ? model.model.slice(neonModel.length+1) : model.effort;
}

export function withModelEffort(model:Model,effort:string):Model {
  return {...model,model:isNeon(model)?neonModel:model.model,effort:effort||undefined};
}

type ModelChoice = {provider:string; model:string; label:string};

const modelChoices: ModelChoice[] = [
  {provider:'local', model:'Ajax-9B', label:'Ajax 9B'},
  {provider:'anthropic', model:'claude-opus-5-6', label:'Opus 5.6'},
  {provider:'anthropic', model:'claude-sonnet-5-6', label:'Sonnet 5.6'},
  {provider:'anthropic', model:'claude-opus-5-5', label:'Opus 5.5'},
  {provider:'anthropic', model:'claude-sonnet-5-5', label:'Sonnet 5.5'},
  {provider:'openai', model:'gpt-5.4', label:'GPT-5.4'},
];

function subscriptionModel(model:Model, accounts:Checks):AccountModel|undefined {
  const [provider] = subscriptionEntries.find(([id])=>model.provider===`${id}-subscription`) ?? [];
  if (!provider) return;
  const models = accounts[provider]?.account?.models ?? [];
  if (provider==='codex' && model.model==='codex-default') {
    return models.find(choice=>choice.is_default) ?? models[0];
  }
  const slug = isNeon(model) ? neonModel : model.model;
  return models.find(choice=>choice.id===slug || choice.aliases?.includes(slug));
}

export function reasoningLevels(model:Model, accounts:Checks):ReadonlyArray<readonly [string,string]> {
  if (model.provider.endsWith('-subscription')) {
    const selected = subscriptionModel(model,accounts);
    return selected?.efforts.map(id=>[id, effortLevels.find(([level])=>level===id)?.[1] ?? id[0].toUpperCase()+id.slice(1)]) ?? [];
  }
  if (model.provider==='anthropic' && modelChoices.some(choice=>choice.provider===model.provider&&choice.model===model.model)) return effortLevels;
  if (model.provider==='openai' && model.model==='gpt-5.4') return effortLevels.slice(0,4);
  return [];
}

export function modelLabel(model:Model, accounts:Checks) {
  const selected = subscriptionModel(model,accounts);
  if (selected) return selected.label;
  if (isNeon(model)) return 'Gemini 4 Neon';
  if (model.provider==='codex-subscription' && model.model==='codex-default') return 'Codex default';
  const label = modelChoices.find(choice=>choice.model===model.model&&choice.provider===model.provider)?.label;
  return label ? (model.provider==='anthropic' ? 'Claude '+label : label) : model.model || 'Choose a model';
}

const tabs = [
  {id:'favorites', label:'Favorites'},
  {id:'codex', label:'ChatGPT'},
  {id:'claude', label:'Claude'},
  {id:'antigravity', label:'Antigravity'},
  {id:'local', label:'Local'},
] as const;
type Tab = typeof tabs[number]['id'];
type ProviderTab = Exclude<Tab,'favorites'>;
type CatalogChoice = ModelChoice & {tab:ProviderTab; connection?:string};
export type Checks = Partial<Record<Subscription,ProviderCheck>>;
const previewCount = 6;

const modelKey = (model:Model) => `${model.provider}:${isNeon(model) ? neonModel : model.model}`;

function groupFor(provider:string):ProviderTab|undefined {
  if (['openai','codex-cli','codex-subscription'].includes(provider)) return 'codex';
  if (['anthropic','claude-cli','claude-subscription'].includes(provider)) return 'claude';
  if (['gemini','gemini-cli','antigravity-subscription'].includes(provider)) return 'antigravity';
  if (provider==='local') return 'local';
}

function catalog(accounts:Checks, current:Model):CatalogChoice[] {
  const choices:CatalogChoice[] = [];
  for (const [tab] of subscriptionEntries) {
    const account = accounts[tab]?.account;
    if (account?.status!=='connected') continue;
    for (const model of account.models ?? []) {
      choices.push({tab,provider:`${tab}-subscription`,model:model.id,label:model.label,connection:'T3 Code'});
    }
  }
  for (const model of modelChoices) {
    const tab = groupFor(model.provider);
    if (!tab) continue;
    const label = tab==='claude' ? 'Claude '+model.label : model.label;
    const connection = model.provider.endsWith('-subscription') ? 'Subscription'
      : ['openai','anthropic'].includes(model.provider) ? 'API key' : undefined;
    choices.push({...model,tab,label,connection});
  }
  const tab = groupFor(current.provider);
  if (tab && current.model && !choices.some(choice=>modelKey(choice)===modelKey(current))) {
    choices.push({...current,tab,label:modelLabel(current,accounts),connection:'Current selection'});
  }
  return choices;
}

function ProviderMark({tab}:{tab:Tab}) {
  if (tab==='favorites') return <Star size={15} aria-hidden="true"/>;
  if (tab==='local') return <Server size={15} aria-hidden="true"/>;
  return <img className={`model-provider-mark mark-${tab}`} src={subscriptions[tab].logo} alt="" draggable={false}/>;
}

type PickerProps = {
  role:string;
  model:Model;
  change:(model:Model)=>void;
  accounts:Checks;
  favorites:string[];
  toggleFavorite:(key:string)=>void;
  manageProviders:()=>void;
  triggerClass:string;
  children:ReactNode;
  preferAbove?:boolean;
  disabled?:boolean;
  shortcut?:boolean;
  showReasoning?:boolean;
};

export function ModelPicker({role,model,change,accounts,favorites,toggleFavorite,manageProviders,
  triggerClass,children,preferAbove=false,disabled=false,shortcut=false,showReasoning=true}:PickerProps) {
  const id = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const [open,setOpen] = useState(false);
  const [tab,setTab] = useState<Tab>('codex');
  const [query,setQuery] = useState('');
  const [expanded,setExpanded] = useState(false);
  const [custom,setCustom] = useState(false);
  const results = useRef<HTMLUListElement>(null);
  const choices = catalog(accounts,model);
  const currentKey = modelKey(model);
  const queryWords = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const matches = choices.filter(choice=>{
    if (!queryWords.length) return tab==='favorites' ? favorites.includes(modelKey(choice)) : choice.tab===tab;
    const provider = tabs.find(tab=>tab.id===choice.tab)?.label;
    const text = `${choice.label} ${choice.model} ${choice.connection ?? ''} ${provider}`.toLowerCase();
    return queryWords.every(word=>text.includes(word));
  });
  matches.sort((a,b)=>Number(favorites.includes(modelKey(b)))-Number(favorites.includes(modelKey(a))));
  const canExpand = !queryWords.length && tab!=='favorites' && matches.length>previewCount;
  const visible = canExpand&&!expanded ? matches.slice(0,previewCount) : matches;
  const showSelected = queryWords.length>0 || tab==='favorites' || groupFor(model.provider)===tab;
  const levels = showSelected ? reasoningLevels(model,accounts) : [];
  const effortOptions = [['','Model default'],...levels];
  const selectedEffort = modelEffort(model) ?? '';
  const providerCheck = tab==='codex'||tab==='claude'||tab==='antigravity' ? accounts[tab] : undefined;
  const shortcutName = /Mac/i.test(navigator.platform) ? '⌘' : 'Ctrl+';

  function show() {
    const provider = groupFor(model.provider);
    setTab(provider ?? (favorites.length ? 'favorites' : 'codex'));
    setQuery('');
    const withinProvider = choices.filter(choice=>choice.tab===provider);
    withinProvider.sort((a,b)=>Number(favorites.includes(modelKey(b)))-Number(favorites.includes(modelKey(a))));
    setExpanded(withinProvider.findIndex(choice=>modelKey(choice)===currentKey)>=previewCount);
    setCustom(false);
    setOpen(true);
  }

  function close(restoreFocus=false) {
    setOpen(false);
    if (restoreFocus) trigger.current?.focus();
  }

  useLayoutEffect(()=>{
    if (!shortcut || disabled) return;
    function openFromKeyboard(event:globalThis.KeyboardEvent) {
      if (event.isComposing || event.repeat || !event.shiftKey || !(event.ctrlKey||event.metaKey) || event.altKey || event.key.toLowerCase()!=='m') return;
      if (document.querySelector('[data-model-picker], dialog[open]')) return;
      event.preventDefault();
      trigger.current?.click();
    }
    window.addEventListener('keydown',openFromKeyboard);
    return ()=>window.removeEventListener('keydown',openFromKeyboard);
  },[shortcut,disabled]);

  useLayoutEffect(()=>{
    if (!open || disabled || !panel.current || !trigger.current) return;
    const popup = panel.current;
    const anchor = trigger.current;
    function position() {
      const bounds = anchor.getBoundingClientRect();
      const {offsetWidth:width,offsetHeight:height} = popup;
      const gap = 8;
      let top = bounds.bottom+gap;
      if (preferAbove || (top+height>window.innerHeight-gap && bounds.top>window.innerHeight-bounds.bottom)) {
        top = bounds.top-height-gap;
      }
      popup.style.left = `${Math.max(gap,Math.min(bounds.right-width,window.innerWidth-width-gap))}px`;
      popup.style.top = `${Math.max(gap,Math.min(top,window.innerHeight-height-gap))}px`;
    }
    function dismissOutside(event:PointerEvent) {
      if (event.target instanceof Node && !popup.contains(event.target) && !anchor.contains(event.target)) setOpen(false);
    }
    position();
    const observer = new ResizeObserver(position);
    observer.observe(popup);
    observer.observe(anchor);
    window.addEventListener('resize',position);
    window.addEventListener('scroll',position,true);
    document.addEventListener('pointerdown',dismissOutside,true);
    return ()=>{
      observer.disconnect();
      window.removeEventListener('resize',position);
      window.removeEventListener('scroll',position,true);
      document.removeEventListener('pointerdown',dismissOutside,true);
    };
  },[open,disabled,preferAbove]);

  useLayoutEffect(()=>{
    if (!open || disabled) return;
    if (custom) panel.current?.querySelector<HTMLSelectElement>('[aria-label="Provider"]')?.focus();
    else search.current?.focus();
  },[open,disabled,custom]);

  useLayoutEffect(()=>{
    if (results.current) results.current.scrollTop=0;
  },[tab,query]);

  function selectTab(next:Tab, focusSearch=true) {
    setTab(next);
    setQuery('');
    setExpanded(false);
    if (focusSearch) search.current?.focus();
  }

  function selectModel(choice:CatalogChoice) {
    if (modelKey(choice)!==currentKey) change({provider:choice.provider,model:choice.model});
  }

  function onKey(event:KeyboardEvent<HTMLDivElement>) {
    if (event.nativeEvent.isComposing) return;
    if (event.key==='Escape') {
      event.preventDefault();
      event.stopPropagation();
      close(true);
      return;
    }
    if (custom) return;
    if ((event.ctrlKey||event.metaKey) && !event.altKey && !event.shiftKey && /^[1-9]$/.test(event.key)) {
      const choice = visible[Number(event.key)-1];
      if (!choice) return;
      event.preventDefault();
      event.stopPropagation();
      selectModel(choice);
      return;
    }
    if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey || !(event.target instanceof HTMLElement)) return;
    const fromSearch = event.target===search.current;
    const fromModel = event.target.hasAttribute('data-picker-model');
    const fromEffort = event.target.hasAttribute('data-picker-effort');
    const modelButtons = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>('[data-picker-model]'));
    const effortButtons = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>('[data-picker-effort]'));
    if (showReasoning && (fromSearch || fromModel) && event.key==='ArrowRight' &&
      (!fromSearch || search.current?.selectionStart===query.length)) {
      if (fromModel) {
        const choice = visible[modelButtons.findIndex(button=>button===event.target)];
        if (choice) selectModel(choice);
      }
      requestAnimationFrame(()=>{
        const options = panel.current;
        (options?.querySelector<HTMLButtonElement>('[data-picker-effort][aria-pressed="true"]') ??
          options?.querySelector<HTMLButtonElement>('[data-picker-effort]'))?.focus();
      });
      event.preventDefault();
    } else if (fromEffort && event.key==='ArrowLeft') {
      (modelButtons.find(button=>button.getAttribute('aria-pressed')==='true') ?? search.current)?.focus();
      event.preventDefault();
    } else if (fromSearch && event.key==='Enter' && visible[0]) {
      selectModel(visible[0]);
      event.preventDefault();
    } else if ((fromSearch || fromModel || fromEffort) && ['ArrowDown','ArrowUp'].includes(event.key)) {
      const buttons = fromEffort ? effortButtons : modelButtons;
      const advance = event.key==='ArrowDown';
      const index = buttons.findIndex(button=>button===event.target);
      const next = fromSearch ? buttons[advance ? 0 : buttons.length-1] : buttons[index+(advance ? 1 : -1)];
      (next ?? (fromModel&&!advance ? search.current : undefined))?.focus();
      event.preventDefault();
    }
  }

  return <>
    <button type="button" ref={trigger} className={triggerClass} disabled={disabled} aria-label={`${role} model`}
      aria-haspopup="dialog" aria-expanded={open&&!disabled} aria-controls={open&&!disabled ? id : undefined}
      onClick={()=>open ? close() : show()}>{children}</button>
    {open&&!disabled&&createPortal(
      <div ref={panel} id={id} data-model-picker className="model-popover" role="dialog" aria-labelledby={id+'-title'} onKeyDown={onKey}>
        <div className="model-popover-title">
          <h2 id={id+'-title'}>{role} model</h2>
          <button type="button" className="icon" aria-label="Close model picker" onClick={()=>close(true)}><X size={16}/></button>
        </div>
        {custom ? <CustomModel model={model} change={change} accounts={accounts}/> : <>
          <nav className="model-provider-tabs" aria-label="Model providers">
            {tabs.map(({id,label},index)=><button key={id} type="button" aria-pressed={tab===id&&!queryWords.length}
              onClick={()=>selectTab(id)}
              onKeyDown={event=>{
                if (event.key!=='ArrowLeft' && event.key!=='ArrowRight') return;
                const next=(index+(event.key==='ArrowRight' ? 1 : tabs.length-1))%tabs.length;
                selectTab(tabs[next].id,false);
                event.currentTarget.parentElement?.querySelectorAll('button')[next]?.focus();
                event.preventDefault();
              }}>
              <ProviderMark tab={id}/><span>{label}</span>
            </button>)}
          </nav>
          <div className={`model-popover-grid ${showReasoning?'':'model-list-only'}`}>
            <div className="model-list-pane">
              <label className="model-search">
                <Search size={16} aria-hidden="true"/>
                <input ref={search} type="search" aria-label="Search models" placeholder="Search models…"
                  value={query} onChange={event=>setQuery(event.target.value)}/>
              </label>
              <ul ref={results} className="model-results" aria-label={queryWords.length ? 'Search results' : tabs.find(item=>item.id===tab)?.label+' models'}>
                {visible.map((choice,index)=>{
                  const key = modelKey(choice);
                  const favorite = favorites.includes(key);
                  return <li key={key} className={key===currentKey?'model-result selected':'model-result'}>
                    <button type="button" data-picker-model className="model-result-button" aria-pressed={key===currentKey}
                      aria-keyshortcuts={index<9?`Control+${index+1} Meta+${index+1}`:undefined} onClick={()=>selectModel(choice)}>
                      <ProviderMark tab={choice.tab}/>
                      <span className="model-result-name"><strong>{choice.label}</strong>{choice.connection&&<small>{choice.connection}</small>}</span>
                      {key===currentKey&&<Check size={15} aria-hidden="true"/>}
                    </button>
                    <button type="button" className="model-star" aria-label={`${favorite?'Remove':'Add'} ${choice.label} ${favorite?'from':'to'} favorites`}
                      aria-pressed={favorite} onClick={()=>toggleFavorite(key)}><Star size={15}/></button>
                    {index<9&&<kbd aria-hidden="true">{shortcutName}{index+1}</kbd>}
                  </li>;
                })}
                {!visible.length&&<li className="model-empty">{queryWords.length?'No matching models.':tab==='favorites'?'Star a model to find it here.':providerCheck?.pending?'Checking T3 Code models…':'No models available.'}</li>}
                {!queryWords.length&&providerCheck?.account?.catalog_error&&<li className="model-empty" role="status">{providerCheck.account.catalog_error}</li>}
                {canExpand&&<li><button type="button" className="model-show-more" aria-expanded={expanded} onClick={()=>setExpanded(!expanded)}>
                  <ChevronRight size={14} aria-hidden="true"/>{expanded?'Show fewer':`Show ${matches.length-previewCount} more`}
                </button></li>}
              </ul>
            </div>
            {showReasoning&&<div className="model-reasoning" role="group" aria-label="Reasoning">
              <h3>Reasoning</h3>
              {showSelected&&model.model&&<p className="model-reasoning-name">{modelLabel(model,accounts)}</p>}
              {levels.length>0 ? effortOptions.map(([level,label])=>
                <button key={level} type="button" data-picker-effort aria-pressed={selectedEffort===level}
                  onClick={()=>change(withModelEffort(model,level))}>
                  {label}{selectedEffort===level&&<Check size={15}/>}
                </button>
              ) : <p className="model-empty">{showSelected&&model.model?'Uses preset reasoning.':'Select a model to see its options.'}</p>}
            </div>}
          </div>
        </>}
        <div className="model-popover-footer">
          <button type="button" className="quiet" onClick={()=>setCustom(!custom)}>
            <SlidersHorizontal size={14}/>{custom?'Browse models':'Custom model'}
          </button>
          <button type="button" className="quiet" onClick={()=>{close();manageProviders();}}>
            <Settings2 size={14}/> Providers
          </button>
        </div>
      </div>,document.body)}
  </>;
}

function CustomModel({model,change,accounts}:{model:Model;change:(model:Model)=>void;accounts:Checks}) {
  return <div className="model-editor model-advanced">
    <label>Provider
      <select aria-label="Provider" value={model.provider} onChange={event=>{
        const provider=event.target.value;
        const [subscription] = subscriptionEntries.find(([id])=>provider===`${id}-subscription`) ?? [];
        const models = subscription ? accounts[subscription]?.account?.models ?? [] : [];
        change({provider,model:provider==='local'?'Ajax-9B':(models.find(item=>item.is_default)??models[0])?.id??''});
      }}>
        {subscriptionEntries.filter(([provider])=>accounts[provider]?.account?.status==='connected'||model.provider===`${provider}-subscription`).map(([provider,details])=>
          <option key={provider} value={`${provider}-subscription`}>{provider==='antigravity'?details.name:details.account}</option>)}
        {providers.map(([id,label])=><option key={id} value={id}>{label}</option>)}
      </select>
    </label>
    <label>Model ID
      <input aria-label="Model ID" value={model.model} placeholder="Enter model ID" onChange={event=>change({...model,model:event.target.value,effort:undefined})}/>
    </label>
    {model.provider.endsWith('-cli')&&<>
      <label>Fallback provider
        <select aria-label="Fallback provider" value={model.fallback?.provider||''} onChange={event=>{
          const provider=event.target.value;
          change({...model,fallback:provider?{provider,model:provider==='local'?'Ajax-9B':''}:undefined});
        }}>
          <option value="">Select provider</option>
          {providers.filter(([id])=>!id.endsWith('-cli')).map(([id,label])=><option key={id} value={id}>{label}</option>)}
        </select>
      </label>
      {model.fallback&&<label>Fallback model
        <input aria-label="Fallback model" value={model.fallback.model} onChange={event=>change({...model,fallback:{...model.fallback!,model:event.target.value}})}/>
      </label>}
    </>}
  </div>;
}
