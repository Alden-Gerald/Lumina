import {useEffect, useRef, useState} from 'react';
import {invoke} from '@tauri-apps/api/core';
// Standalone marks from OpenAI Brand, claude.com, and Antigravity Press.
import openaiLogo from './assets/providers/openai.svg';
import claudeLogo from './assets/providers/claude.png';
import antigravityLogo from './assets/providers/antigravity.svg';

export const subscriptions = {
  codex: {name:'Codex', account:'ChatGPT subscription', command:'codex', logo:openaiLogo},
  claude: {name:'Claude Code', account:'Claude subscription', command:'claude', logo:claudeLogo},
  antigravity: {name:'Antigravity', account:'Google AI subscription', command:'agy', logo:antigravityLogo},
};
export type Subscription = keyof typeof subscriptions;
type Limit = {label:string; remaining:number; resets_at?:number; reset_label?:string};
export type AccountModel = {id:string; label:string; efforts:string[]; is_default:boolean; aliases?:string[]};
export type Account = {
  status:'connected'|'other-auth'|'signed-out'|'missing';
  plan?:string;
  limits:Limit[];
  models?:AccountModel[];
  catalog_error?:string;
};
export type ProviderCheck = {account?:Account; error?:string; pending?:boolean};

export const subscriptionEntries = Object.entries(subscriptions) as [Subscription, typeof subscriptions[Subscription]][];
export const readProviderAccount = (provider:Subscription, includeUsage=false) => invoke<Account>('provider_status',{provider,includeUsage});


export const logoutProvider = (provider:Subscription) => invoke<void>('provider_logout',{provider});

export function useProviderAccounts() {
  const [checks,setChecks] = useState<Partial<Record<Subscription,ProviderCheck>>>({});

  const request = useRef(0);

  async function refresh(includeUsage=false){
    const current = ++request.current;
    setChecks(previous=>Object.fromEntries(subscriptionEntries.map(([provider])=>[provider,{...previous[provider],pending:true,error:undefined}])));
    const results = await Promise.all(subscriptionEntries.map(async ([provider])=>{
      let check: ProviderCheck;
      try {
        check = {account:await readProviderAccount(provider,includeUsage)};
      } catch(error) {
        check = {error:String(error)};
      }
      if (current===request.current) setChecks(previous=>({...previous,[provider]:check}));
      return [provider,check] as const;
    }));
    const updated: Partial<Record<Subscription,ProviderCheck>> = Object.fromEntries(results);
    return updated;
  }

  useEffect(()=>{void refresh();},[]);
  return {checks,setChecks,refresh};
}
