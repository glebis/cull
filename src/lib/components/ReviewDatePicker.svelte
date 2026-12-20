<script lang="ts">
    import { tick } from 'svelte';
    import { dayKey } from '../today';

    let { value, onchange }: {value:string; onchange:(value:string)=>void} = $props();
    let open = $state(false);
    let cursor = $state(new Date());
    let trigger: HTMLButtonElement;
    let panel = $state<HTMLDivElement>();
    let root: HTMLDivElement;
    const label = new Intl.DateTimeFormat('en-GB',{day:'numeric',month:'short',year:'numeric'});
    const full = new Intl.DateTimeFormat('en-GB',{dateStyle:'full'});
    const month = new Intl.DateTimeFormat('en-GB',{month:'long',year:'numeric'});
    const weeks = ['Mon','Tue','Wed','Thu','Fri','Sat','Sun'];
    const dateFor = (key:string)=>key ? new Date(key+'T12:00:00') : new Date();
    let today = $derived(dayKey(new Date()));
    let dates = $derived.by(()=>{
        const first = new Date(cursor.getFullYear(),cursor.getMonth(),1,12);
        const offset=(first.getDay()+6)%7;
        return Array.from({length:42},(_,i)=>new Date(first.getFullYear(),first.getMonth(),1-offset+i,12));
    });
    async function focusDay(){
        await tick();
        panel?.querySelector<HTMLButtonElement>('[tabindex="0"][data-day]')?.focus();
    }
    function close(restore=false){
        open=false;
        if(restore)trigger.focus();
    }
    function pick(key:string){onchange(key);close(true)}
    function toggle(){
        if(open){close(true);return}
        cursor=dateFor(value);open=true;void focusDay();
    }
    function moveMonth(delta:number,focus=false){
        const y=cursor.getFullYear(), m=cursor.getMonth()+delta;
        cursor=new Date(y,m,Math.min(cursor.getDate(),new Date(y,m+1,0).getDate()),12);
        if(focus)void focusDay();
    }
    function keys(e:KeyboardEvent){
        if(e.key==='Escape'){e.preventDefault();e.stopPropagation();close(true);return}
        if(!(e.target instanceof HTMLElement)||!e.target.hasAttribute('data-day'))return;
        if(e.key==='PageUp'||e.key==='PageDown'){
            e.preventDefault();moveMonth((e.key==='PageUp'?-1:1)*(e.shiftKey?12:1),true);return;
        }
        const offset=(cursor.getDay()+6)%7;
        const delta:Record<string,number>={ArrowLeft:-1,ArrowRight:1,ArrowUp:-7,ArrowDown:7,Home:-offset,End:6-offset};
        if(!(e.key in delta))return;
        e.preventDefault();
        cursor=new Date(cursor.getFullYear(),cursor.getMonth(),cursor.getDate()+delta[e.key],12);
        void focusDay();
    }
</script>

<svelte:window onpointerdown={e=>{if(open&&e.target instanceof Node&&!root.contains(e.target))close()}}/>
<div class="date" bind:this={root} onfocusout={e=>{if(open&&e.relatedTarget instanceof Node&&!e.currentTarget.contains(e.relatedTarget))close()}}>
    <button class="trigger" bind:this={trigger} onclick={toggle} aria-label={'Review date: '+(value?label.format(dateFor(value)):'All dates')} aria-expanded={open} aria-haspopup="dialog">
        <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" stroke="currentColor"><rect x="2.5" y="3.5" width="11" height="10" rx="1.5"/><path d="M5 2v3m6-3v3M3 7h10"/></svg>
        {value?label.format(dateFor(value)):'All dates'}
    </button>
    {#if open}
        <div class="calendar cull-surface-enter" role="dialog" tabindex="-1" aria-label="Choose review date" bind:this={panel} onkeydown={keys}>
            <div class="month">
                <strong aria-live="polite">{month.format(cursor)}</strong>
                <button aria-label="Previous month" onclick={()=>moveMonth(-1)}>‹</button>
                <button aria-label="Next month" onclick={()=>moveMonth(1)}>›</button>
            </div>
            <div class="dates">
                {#each weeks as weekday}<span class="weekday">{weekday}</span>{/each}
                {#each dates as date (dayKey(date))}
                    {@const key=dayKey(date)}
                    <button class="day" class:outside={date.getMonth()!==cursor.getMonth()} data-day
                        aria-label={full.format(date)} aria-current={key===today?'date':undefined}
                        aria-pressed={key===value} tabindex={key===dayKey(cursor)?0:-1}
                        onclick={()=>pick(key)}>{date.getDate()}</button>
                {/each}
            </div>
            <div class="presets"><button onclick={()=>pick(today)}>Today</button><button onclick={()=>pick('')}>All dates</button></div>
        </div>
    {/if}
</div>

<style>
    .date{position:relative}
    button{font:inherit;color:var(--text);background:transparent;border:1px solid transparent;border-radius:var(--radius);cursor:pointer}
    button:focus-visible{outline:2px solid var(--blue);outline-offset:-1px}
    .trigger{display:flex;align-items:center;gap:8px;padding:6px 9px;background:transparent;white-space:nowrap}
    .trigger svg{width:15px;height:15px;color:var(--text-secondary)}
    .trigger[aria-expanded=true]{color:var(--blue);background:color-mix(in srgb,var(--blue) 12%,var(--surface))}
    .calendar{position:absolute;z-index:5;inset:auto auto auto 0;margin-top:8px;width:min(17rem,calc(100vw - 42px));box-sizing:border-box;padding:12px;background:color-mix(in srgb,var(--text) 5%,var(--surface));border-radius:8px;box-shadow:0 12px 30px color-mix(in srgb,var(--bg) 75%,transparent);font-size:13px}
    .month,.presets{display:flex;align-items:center;gap:4px}
    .month{margin-bottom:8px}
    .month strong{flex:1;font-weight:600}
    .month button{width:30px;height:30px;font-size:20px;line-height:1}
    .dates{display:grid;grid-template-columns:repeat(7,minmax(0,1fr));gap:2px}
    .weekday{text-align:center;color:var(--text-caption);font-size:10px;padding-block:4px}
    .day{height:30px;padding:0;font-variant-numeric:tabular-nums}
    .outside{color:var(--text-secondary)}
    .day[aria-current=date]{text-decoration:underline;text-underline-offset:4px;text-decoration-color:var(--blue)}
    .day[aria-pressed=true]{background:var(--blue);border-color:var(--blue);color:var(--bg);font-weight:700}
    button:hover:not([aria-pressed=true]){background:color-mix(in srgb,var(--blue) 16%,var(--surface));color:var(--text)}
    .presets{margin-top:8px;padding-top:4px;justify-content:space-between}
    .presets button{padding:5px 7px;color:var(--text-secondary)}
</style>
