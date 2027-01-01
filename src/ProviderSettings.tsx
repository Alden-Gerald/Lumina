import {useEffect, useRef, useState} from 'react';
import {createPortal} from 'react-dom';
import {Activity, ArrowUpRight, LogOut, RefreshCw} from 'lucide-react';
import {subscriptionEntries, logoutProvider, subscriptions, type useProviderAccounts, type Subscription} from './ProviderAccounts';
import {ProviderWizard} from './ProviderWizard';
import type {Theme} from './Shell';

function resetLabel(timestamp?:number){
  if(!timestamp)return '';
  return new Intl.DateTimeFormat(undefined,{month:'short',day:'numeric',hour:'numeric',minute:'2-digit'}).format(new Date(timestamp*1000));
}

export function ProviderSettings({openSession, theme, accounts}:{openSession:(provider:Subscription,usage?:boolean)=>void; theme:Theme; accounts:ReturnType<typeof useProviderAccounts>}){
  const {checks,setChecks,refresh} = accounts;
  useEffect(()=>{void refresh(true);},[]);
  const [wizard,setWizard]=useState<{provider?:Subscription}>();
  const logoutDialog = useRef<HTMLDialogElement>(null);
  const [loggingOut,setLoggingOut] = useState(false);
  const [logoutMessage,setLogoutMessage] = useState('');
  const checking = Object.values(checks).some(check=>check?.pending);
  const logoutTargets = subscriptionEntries.filter(([provider])=>{
    const state = checks[provider]?.account?.status;
    return state!=='missing' && state!=='signed-out';
  });

  async function logoutAll(){
    if(loggingOut||checking||!logoutTargets.length)return;
    setLoggingOut(true);
    setLogoutMessage('');
    const results = await Promise.all(logoutTargets.map(async ([provider])=>{
      try {
        await logoutProvider(provider);
        return {provider};
      } catch(error) {
        return {provider,error:String(error)};
      }
    }));
    const refreshed = await refresh(true);
    const failures = results.flatMap(({provider,error})=>{
      const state = refreshed[provider]?.account?.status;
      const issue = error ?? (state==='signed-out'||state==='missing' ? undefined : 'Sign-out could not be verified.');
      return issue ? [`${subscriptions[provider].name} — ${issue}`] : [];
    });
    setLogoutMessage(failures.length ? `Could not log out of ${failures.join(' • ')}` : 'Provider sign-out finished.');
    setLoggingOut(false);
    logoutDialog.current?.close();
  }

  return <div className="provider-settings">
    <div className="provider-heading">
      <p>Connect the account you use with each provider’s CLI.</p>
      <div className="provider-actions">
        <button className="quiet" type="button" disabled={checking} onClick={()=>void refresh(true)}>
          <RefreshCw size={14}/> Refresh
        </button>
        <button className="primary" type="button" onClick={()=>setWizard({})}>Connect provider</button>
      </div>
    </div>
    {subscriptionEntries.map(([provider,details])=>{
      const check=checks[provider];
      const state=check?.account?.status;
      const connected=state==='connected';
      const available=state!=='missing'&&!check?.pending;
      const label=check?.pending?'Checking…':check?.error?'Unavailable':connected?'Connected':state==='other-auth'?'Other credentials':state==='missing'?'CLI missing':'Signed out';
      return <article className="provider-card" key={provider}>
        <div className="provider-card-header">
          <span className={`provider-mark provider-${provider}`}><img src={details.logo} alt=""/></span>
          <div className="provider-name"><strong>{details.name}</strong><small>{details.account}{connected&&check?.account?.plan?' · '+check.account.plan:''}</small></div>
          <span className={`status ${connected?'active-status':''}`}><i/>{label}</span>
        </div>
        {!!check?.account?.limits.length&&<div className="provider-limits">
          {check.account.limits.map((limit,index)=><div className="provider-limit" key={index}>
            <div><span>{limit.label}</span><strong>{Math.round(limit.remaining)}% left</strong></div>
            <progress aria-label={limit.label+' remaining'} value={limit.remaining} max={100}/>
            {(limit.reset_label||limit.resets_at)&&<small>Resets {limit.reset_label||resetLabel(limit.resets_at)}</small>}
          </div>)}
        </div>}
        {check?.error&&<p className="muted" role="status">{check.error}</p>}
        {check?.account?.catalog_error&&<p className="muted" role="status">{check.account.catalog_error}</p>}
        {!!check?.account?.models?.length&&<p className="muted">{check.account.models.length} models via T3 Code</p>}
        {state==='missing'&&<p className="muted">Install the {details.command} CLI to connect.</p>}
        {connected&&!check?.pending&&!check?.account?.limits.length&&<p className="muted">No usage limits reported. Try Refresh or check the provider CLI.</p>}
        {state!=='missing'&&<div className="provider-actions">
          <button className="quiet" type="button" disabled={!available} onClick={()=>setWizard({provider})}>
            {connected?'Sign in again':'Sign in'} <ArrowUpRight size={14}/>
          </button>
          {connected&&provider!=='codex'&&!check?.pending&&!check?.account?.limits.length&&<button className="quiet" type="button" onClick={()=>openSession(provider,true)}>
            <Activity size={14}/>{provider==='claude'?'Open CLI for /usage':'View usage'}
          </button>}
        </div>}
      </article>;
    })}
    {wizard&&<ProviderWizard
      checks={checks}
      initialProvider={wizard.provider}
      theme={theme}
      dismiss={()=>setWizard(undefined)}
      onVerified={(provider,account)=>{
        setChecks(previous=>({...previous,[provider]:{account}}));
        void refresh(true);
      }}
    />}
    <div className="provider-signout">
      <p className="muted" role="status">{logoutMessage}</p>
      <button className="quiet" type="button" disabled={checking||!logoutTargets.length} onClick={()=>logoutDialog.current?.showModal()}>
        <LogOut size={14}/> Log out all
      </button>
    </div>
    {createPortal(<dialog ref={logoutDialog} className="provider-wizard logout-dialog" aria-labelledby="provider-logout-title" onCancel={event=>{if(loggingOut)event.preventDefault();}}>
      <header className="wizard-header"><h2 id="provider-logout-title">Log out of all AI providers?</h2></header>
      <div className="wizard-body">
        <p>This signs out of Codex, Claude Code, and Antigravity on this computer. Other apps that share these CLI sessions may ask you to sign in again.</p>
      </div>
      <footer className="wizard-footer">
        <button className="quiet" disabled={loggingOut} onClick={()=>logoutDialog.current?.close()}>Cancel</button>
        <button className="primary" disabled={loggingOut} onClick={()=>void logoutAll()}>{loggingOut?'Logging out…':'Log out all'}</button>
      </footer>
    </dialog>, document.body)}
    <p className="provider-note">Sign-in and billing are handled by the provider’s CLI. Connect Claude or ChatGPT to use subscription models in Orchestration.</p>
  </div>;
}
