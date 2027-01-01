import {useEffect, useRef, useState} from 'react';
import {createPortal} from 'react-dom';
import {ArrowLeft, ArrowRight, Check, RefreshCw, Terminal as TerminalIcon, X} from 'lucide-react';
import {Shell, type Theme} from './Shell';
import {readProviderAccount, subscriptionEntries, subscriptions, type Account, type ProviderCheck, type Subscription} from './ProviderAccounts';

type Props = {
  checks: Partial<Record<Subscription,ProviderCheck>>;
  initialProvider?: Subscription;
  theme: Theme;
  dismiss: () => void;
  onVerified: (provider:Subscription, account:Account) => void;
};

const steps = ['Provider', 'Sign in', 'Verify'] as const;

export function ProviderWizard({checks, initialProvider, theme, dismiss, onVerified}:Props) {
  const dialog = useRef<HTMLDialogElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const [provider, setProvider] = useState<Subscription>();
  const [choice, setChoice] = useState(initialProvider);
  const [step, setStep] = useState(0);
  const [session, setSession] = useState<string>();
  const [sessionEnded, setSessionEnded] = useState(false);
  const [sessionError, setSessionError] = useState('');
  const [result, setResult] = useState<ProviderCheck>({});
  const details = provider ? subscriptions[provider] : undefined;
  const connected = result.account?.status === 'connected';
  const choiceCheck = choice ? checks[choice] : undefined;

  useEffect(() => { dialog.current?.showModal(); }, []);
  useEffect(() => { heading.current?.focus(); }, [step]);

  function startSession() {
    setSessionError('');
    setSessionEnded(false);
    setSession(crypto.randomUUID());
  }

  function selectProvider() {
    if (!choice || choiceCheck?.pending || choiceCheck?.account?.status === 'missing') return;
    setProvider(choice);
    setResult({});
    setStep(1);
  }

  function back() {
    if (step === 1) {
      setSession(undefined);
      setStep(0);
    } else {
      setStep(1);
    }
  }

  async function verify() {
    if (!provider || result.pending) return;
    setStep(2);
    setResult({pending:true});
    try {
      const account = await readProviderAccount(provider);
      if (!dialog.current?.open) return;
      setResult({account});
      onVerified(provider, account);
    } catch (error) {
      if (dialog.current?.open) setResult({error:String(error)});
    }
  }

  function verificationMessage() {
    if (result.pending) return 'Checking the provider’s sign-in status…';
    if (result.error) return result.error;
    switch (result.account?.status) {
      case 'connected':
        return result.account.plan ? `Signed in · ${result.account.plan}` : 'Your provider reports that you’re signed in.';
      case 'other-auth':
        return 'The CLI is using other credentials. Go back and sign in with your subscription, then check again.';
      case 'missing':
        return `Install the ${details?.command} CLI before retrying.`;
      default:
        return 'The provider hasn’t confirmed sign-in yet. Finish its prompts, then check again.';
    }
  }

  return createPortal(<dialog ref={dialog} className="provider-wizard" aria-labelledby="provider-wizard-title" onClose={dismiss}>
    <header className="wizard-header">
      <h2 id="provider-wizard-title">Connect an AI provider</h2>
      <button className="icon" aria-label="Close sign-in wizard" onClick={()=>dialog.current?.close()}><X size={18}/></button>
    </header>
    <ol className="wizard-progress" aria-label="Sign-in progress">
      {steps.map((label,index)=><li key={label} aria-current={step===index?'step':undefined} data-complete={index<step}>
        <span aria-hidden="true">{index<step?<Check size={13}/>:index+1}</span>{label}
      </li>)}
    </ol>
    <div className="wizard-body">
      <h3 ref={heading} tabIndex={-1}>{step===0?'Choose a provider':step===1?`Sign in to ${details?.name}`:connected?`${details?.name} is connected`:'Verify your connection'}</h3>
      {step===0&&<fieldset className="wizard-choices" aria-label="AI provider">
        {subscriptionEntries.map(([key, item])=>{
          const check = checks[key];
          const subtitle = check?.pending?'Checking CLI…':check?.account?.status==='missing'?`Install the ${item.command} CLI`:item.account;
          return <label className="wizard-choice" key={key}>
            <input type="radio" name="wizard-provider" checked={choice===key} onChange={()=>setChoice(key)}/>
            <span className={`provider-mark provider-${key}`}><img src={item.logo} alt=""/></span>
            <span><strong>{item.name}</strong><small>{subtitle}</small></span>
          </label>;
        })}
      </fieldset>}
      {step===1&&<>
        <p>Open the sign-in terminal and follow {details?.name}’s prompts. If it opens your browser, finish there and return to Relay.</p>
        {sessionError&&<p className="wizard-feedback" role="alert">{sessionError}</p>}
        {!sessionError&&sessionEnded&&<p className="wizard-feedback" role="status">The sign-in terminal has ended. Check your connection to confirm the result.</p>}
      </>}
      {provider&&session&&<div className="wizard-session" hidden={step!==1} aria-label={`${details?.name} sign-in terminal`}>
        <Shell key={session} id={session} provider={provider} login={false} active={step===1} theme={theme}
          notify={setSessionError} onExit={()=>setSessionEnded(true)}/>
      </div>}
      {step===2&&<p className="wizard-feedback" role="status">{verificationMessage()}</p>}
    </div>
    <footer className="wizard-footer">
      {step>0&&!connected&&<button className="quiet" disabled={result.pending} onClick={back}><ArrowLeft size={15}/> Back</button>}
      {step===0&&<button className="primary" disabled={!choice||choiceCheck?.pending||choiceCheck?.account?.status==='missing'} onClick={selectProvider}>
        Continue <ArrowRight size={15}/>
      </button>}
      {step===1&&<>
        {(!session||sessionEnded||sessionError)&&<button className={session?'quiet':'primary'} onClick={startSession}>
          <TerminalIcon size={15}/> {session?'Restart sign-in':'Open sign-in terminal'}
        </button>}
        {session&&<button className="primary" onClick={()=>void verify()}>Check connection <ArrowRight size={15}/></button>}
      </>}
      {step===2&&(connected
        ? <button className="primary" onClick={()=>dialog.current?.close()}>Done <Check size={15}/></button>
        : <button className="primary" disabled={result.pending} onClick={()=>void verify()}><RefreshCw size={15}/> Check again</button>)}
    </footer>
  </dialog>, document.body);
}
