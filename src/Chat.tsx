import {useEffect, useRef, useState, type ComponentProps} from 'react';
import {invoke} from '@tauri-apps/api/core';
import {ArrowUp, ChevronDown, FileText, MessageSquare, Paperclip, X} from 'lucide-react';
import {ActivityIndicator} from './ActivityIndicator';
import {ModelPicker, modelLabel, type Model} from './ModelPicker';
import relayMark from './assets/relay-glass.png';

type Attachment = {name:string; text:string};
type Message = {role:'user'|'assistant'; text:string; attachments?:Attachment[]; model?:Model};
export type Conversation = {id:string; title:string; messages:Message[]};
type Reply = {text:string; model:Model};

const fileLimit = 48_000;
const maxFiles = 3;
const messageLimit = 24_000;
const encoder = new TextEncoder();

function contextFor(messages:Message[]) {
  const context = [];
  let budget = 300_000;
  for (const {role,text,attachments} of messages.slice(-48).reverse()) {
    const message = {role,text,attachments};
    const size = encoder.encode(JSON.stringify(message)).byteLength + 1;
    if (size > budget) break;
    context.unshift(message);
    budget -= size;
  }
  return context;
}

type Props = {
  visible:boolean;
  thread?:Conversation;
  reset:number;
  model:Model;
  changeModel:(model:Model)=>void;
  picker:Pick<ComponentProps<typeof ModelPicker>,'accounts'|'favorites'|'toggleFavorite'|'manageProviders'>;
  add:(thread:Conversation)=>void;
  append:(id:string,message:Message)=>void;
};

export function ChatWorkspace({visible,thread,reset,model,changeModel,picker,add,append}:Props) {
  const [draft,setDraft] = useState('');
  const [files,setFiles] = useState<Attachment[]>([]);
  const [loadingFiles,setLoadingFiles] = useState(false);
  const [fileError,setFileError] = useState('');
  const [pending,setPending] = useState<Set<string>>(new Set());
  const [errors,setErrors] = useState<Record<string,string>>({});
  const work = useRef(new Set<string>());
  const draftContext = useRef('');
  const fileInput = useRef<HTMLInputElement>(null);
  const bottom = useRef<HTMLDivElement>(null);

  const context = `${thread?.id ?? 'new'}:${reset}`;
  draftContext.current = context;
  const busy = !!thread && pending.has(thread.id);
  const error = thread ? errors[thread.id] : undefined;

  useEffect(()=>{
    setDraft('');
    setFiles([]);
    setFileError('');
    setLoadingFiles(false);
  },[context]);

  useEffect(()=>{
    if (visible) bottom.current?.scrollIntoView({block:'end'});
  },[thread?.id,thread?.messages.length,busy,error,visible]);

  async function attach(selected:FileList) {
    const chosen = Array.from(selected);
    if (chosen.length + files.length > maxFiles) {
      setFileError(`Attach up to ${maxFiles} text files per message.`);
      return;
    }
    setLoadingFiles(true);
    setFileError('');
    try {
      const attachments = await Promise.all(chosen.map(async file=>{
        if (file.size > fileLimit) throw new Error(`${file.name} exceeds the 48 KB limit.`);
        try {
          const text = new TextDecoder('utf-8',{fatal:true}).decode(await file.arrayBuffer());
          if (text.includes('\u0000')) throw new Error('Binary content');
          return {name:file.name,text};
        } catch {
          throw new Error(`${file.name} is not a UTF-8 text file.`);
        }
      }));
      if (draftContext.current===context) setFiles(previous=>[...previous,...attachments]);
    } catch (error) {
      if (draftContext.current===context) setFileError(error instanceof Error ? error.message : String(error));
    } finally {
      if (draftContext.current===context) setLoadingFiles(false);
    }
  }

  async function ask(conversation:Conversation) {
    const {id,messages} = conversation;
    if (work.current.has(id)) return;
    work.current.add(id);
    setPending(new Set(work.current));
    setErrors(previous=>({...previous,[id]:''}));
    try {
      const reply = await invoke<Reply>('chat_reply',{model,messages:contextFor(messages)});
      append(id,{role:'assistant',text:reply.text,model:reply.model});
    } catch (error) {
      setErrors(previous=>({...previous,[id]:String(error)}));
    } finally {
      work.current.delete(id);
      setPending(new Set(work.current));
    }
  }

  function send() {
    const text = draft.trim();
    if (busy || loadingFiles || (!text && !files.length) || !model.model) return;
    if (text.length > messageLimit) {
      setFileError('Use up to 24,000 characters in a message.');
      return;
    }
    const message:Message = {role:'user',text,attachments:files};
    const next:Conversation = thread
      ? {...thread,messages:[...thread.messages,message]}
      : {id:crypto.randomUUID(),title:Array.from(text || files[0].name).slice(0,72).join(''),messages:[message]};
    if (thread) append(next.id,message);
    else add(next);
    setDraft('');
    setFiles([]);
    setFileError('');
    void ask(next);
  }

  return <main className="workspace general-chat" hidden={!visible} aria-label="Chat">
    {thread && <div className="chat-header"><MessageSquare size={15}/><strong>{thread.title}</strong></div>}
    {thread ? <div className="messages">
      <div className="transcript" role="log" aria-label="Chat messages">
        {thread.messages.map((message,index)=><article key={index} className={`message ${message.role==='user'?'user-message':''}`}>
          <div className="message-role">{message.role==='user'?'You':message.model?modelLabel(message.model,picker.accounts):'Relay'}</div>
          {message.text&&<div className="message-body">{message.text}</div>}
          {!!message.attachments?.length&&<div className="chat-file-row">
            {message.attachments.map((file,index)=><span className="chat-file" key={index}><FileText size={13}/>{file.name}</span>)}
          </div>}
        </article>)}
        {busy&&<ActivityIndicator label="Thinking…"/>}
        {error&&<div className="chat-error" role="status">
          <p>{error}</p>
          <button className="quiet" type="button" disabled={!model.model} onClick={()=>void ask(thread)}>Retry</button>
        </div>}
        <div ref={bottom}/>
      </div>
    </div>:<div className="welcome"><div className="welcome-inner">
      <img className="hero-mark" src={relayMark} alt=""/>
      <h1>What’s on your mind?</h1>
    </div></div>}
    <div className={`composer-zone ${thread?'docked':''}`}>
      <div className="composer">
        {!!files.length&&<div className="chat-file-row composer-files">
          {files.map((file,index)=><span className="chat-file" key={index}>
            <FileText size={14}/>{file.name}
            <button type="button" className="icon" aria-label={`Remove ${file.name}`} onClick={()=>setFiles(previous=>previous.filter((_,position)=>position!==index))}><X size={12}/></button>
          </span>)}
        </div>}
        <textarea aria-label="Chat message" placeholder="Ask anything…" value={draft} maxLength={messageLimit}
          onChange={event=>setDraft(event.target.value)}
          onKeyDown={event=>{if(event.key==='Enter'&&!event.shiftKey&&!event.nativeEvent.isComposing){event.preventDefault();send();}}}/>
        <div className="composer-tools">
          <input ref={fileInput} type="file" hidden multiple onChange={event=>{
            if(event.target.files?.length) void attach(event.target.files);
            event.target.value='';
          }}/>
          <button type="button" className="icon chat-attach" title="Attach text files" aria-label="Attach text files"
            disabled={loadingFiles || files.length>=maxFiles} onClick={()=>fileInput.current?.click()}><Paperclip size={17}/></button>
          <ModelPicker {...picker} role="Chat" model={model} change={changeModel} shortcut={visible} preferAbove
            disabled={!visible} triggerClass="composer-model-trigger">
            <span className="composer-model-label">{modelLabel(model,picker.accounts)}</span><ChevronDown size={12}/>
          </ModelPicker>
          <button type="button" className="send" aria-label="Send message"
            disabled={busy||loadingFiles||(!draft.trim()&&!files.length)||!model.model} onClick={send}><ArrowUp size={18}/></button>
        </div>
      </div>
      {fileError&&<p className="chat-attach-error" role="status">{fileError}</p>}
    </div>
  </main>;
}
