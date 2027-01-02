<script lang="ts">
    import { onMount, tick, untrack } from 'svelte';
    import { inspectEyes, setDecision, type ImageWithFile } from '$lib/api';
    import { evidence, rankBurst, type Frame, type Point } from '$lib/eye-ranking';
    import { activeSession } from '$lib/stores';
    import { invalidateImageCache } from '$lib/image-loading';
    import { applyDecisionToCurrentView } from '$lib/rejected-visibility';

    let { items, close }: { items: ImageWithFile[]; close: () => void } = $props();
    let dialog: HTMLDialogElement;
    const frames = $state<Frame[]>(untrack(() => items.map((item, index) => ({
        id: item.image.id, name: item.path.split('/').pop() || 'Untitled', index
    }))));
    let active = $state(0);
    let frame = $derived(frames[active]);
    let analysis = $derived(rankBurst(frames));
    let winner = $derived(analysis.suggestion);
    let progress = $derived(frames.filter(f => f.result || f.error).length);
    let editing = $state(false);
    let marks = $state<Point[]>([]);
    let saving = $state(false);
    let message = $state('');
    let accepted = $state<number[]>([]);
    let isAccepted = $derived(accepted.includes(active) || items[active].selection?.decision === 'accept');
    let cursor = $state<Point>([.5,.5]);
    let editingButton = $state<HTMLButtonElement>();
    let pending = $state('');
    let stopped = false;
    const number = (index: number) => String(index + 1).padStart(2, '0');

    $effect(() => {
        if (analysis.complete && active >= 0) {
            void tick().then(() => dialog?.querySelector('.current')?.scrollIntoView({ block: 'nearest' }));
        }
    });

    onMount(() => {
        dialog.showModal();
        void scan();
        return () => { stopped = true; };
    });

    async function scan() {
        for (const f of frames) {
            if (stopped) return;
            try { f.result = await inspectEyes(f.id); f.automatic = f.result; }
            catch (err) { f.error = String(err); }
        }
    }

    function select(index: number) {
        if (saving) return;
        active = index;
        editing = false;
        marks = [];
        message = '';
    }

    async function navigate(event: KeyboardEvent) {
        event.stopPropagation();
        if (editing && event.target === editingButton && event.key.startsWith('Arrow')) {
            event.preventDefault();
            const axis = event.key === 'ArrowUp' || event.key === 'ArrowDown' ? 1 : 0;
            const sign = event.key === 'ArrowLeft' || event.key === 'ArrowUp' ? -1 : 1;
            cursor[axis] = Math.min(1, Math.max(0, cursor[axis] + sign * (event.shiftKey ? .05 : .005)));
            return;
        }
        if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
        event.preventDefault();
        const list = analysis.ranked;
        const pos = list.findIndex(row => row.frame.index === active);
        select(list[(pos + (event.key === 'ArrowDown' ? 1 : -1) + list.length) % list.length].frame.index);
        await tick();
        dialog.querySelector<HTMLButtonElement>('.current')?.focus();
    }

    async function mark(event: MouseEvent) {
        if (!editing || saving) return;
        const r = (event.currentTarget as HTMLElement).getBoundingClientRect();
        marks.push(event.detail ? [(event.clientX - r.left) / r.width, (event.clientY - r.top) / r.height] : [...cursor]);
        if (marks.length < 2) return;
        saving = true;
        try {
            pending = 'Measuring eyes…';
            const result = await inspectEyes(frame.id, $state.snapshot(marks));
            if (!result.eyes) throw new Error(result.note || 'Mark both eyes again');
            if (frame.automatic?.eyes && evidence({ ...frame, result: frame.automatic, blink: undefined }).status === 'Possible blink' && !frame.blink) {
                message = 'Previous analysis flagged a possible blink. Confirm the eye state.';
            } else message = 'Positions updated for this review.';
            frame.result = result;
            editing = false;
            marks = [];
        } catch (error) { marks.pop(); message = String(error) + " · Select the second eye again."; }
        finally { pending = ""; saving = false; }
    }

    async function decide(restore = false) {
        if (saving || stopped) return;
        const index = restore ? accepted[accepted.length - 1] : active;
        const target = frames[index];
        const decision = restore && items[index].selection?.decision === 'reject' ? 'reject'
            : restore ? 'undecided' : 'accept';
        saving = true;
        pending = 'Saving decision…';
        try {
            await setDecision(target.id, decision, $activeSession?.id ?? null);
            if (restore) accepted.pop();
            else accepted.push(index);
            message = (restore ? 'Restored ' : 'Accepted ') + number(index) + '. Other decisions unchanged.';
            try {
                invalidateImageCache();
                applyDecisionToCurrentView(target.id, decision);
            } catch { message += ' Refresh the library to see this change.'; }
        } catch (err) { message = 'Could not save this decision. ' + String(err); }
        finally { pending = ''; saving = false; }
    }
</script>

<dialog bind:this={dialog} aria-label="Burst review" onkeydown={navigate} oncancel={(e) => { if (saving) e.preventDefault(); else close(); }}>
    <header>
        <h2>Eye sharpness</h2>
        <span aria-live="polite">{progress} / {frames.length} · Local analysis</span>
        <button onclick={close} disabled={saving}>Close</button>
    </header>
    <div class="summary" aria-live="polite">
        {#if !analysis.complete}
            Checking the original files… You can close to stop.
        {:else if winner}
            <button disabled={saving} onclick={() => select(winner!.frame.index)}>Suggested · {number(winner.frame.index)}</button>
            Best detail across both eyes · {winner.score?.toFixed(2)} vs {analysis.ranked[1].score?.toFixed(2)} · {analysis.comparable} of {frames.length} comparable
        {:else}
            {analysis.comparable < 2 ? 'Need two scored frames without blink flags. Check eye positions and blink status.' : 'Too close to call. The top scores are within 5%.'}
        {/if}
    </div>
    <div class="workspace">
        <section aria-label="Eye inspection">
            <div class="caption"><b>{number(active)} · {frame.name}</b><span>{evidence(frame).status}</span></div>
            {#if frame.result}
                <div class="photo">
                    <button bind:this={editingButton} class="picture" disabled={!editing || saving} onclick={mark} aria-label="Mark the two eyes">
                        <img src={'data:image/jpeg;base64,' + frame.result.preview} alt={frame.name} />
                        {#if editing}<i class="cursor" style:left={cursor[0]*100+'%'} style:top={cursor[1]*100+'%'}></i>{/if}
                        {#each editing ? marks : (frame.result.eyes ?? []).map(eye => [eye.x, eye.y]) as point}
                            <i style:left={point[0]*100+'%'} style:top={point[1]*100+'%'}></i>
                        {/each}
                    </button>
                </div>
                {#if frame.result.eyes}
                    <div class="crops">
                        {#each frame.result.eyes as eye, i}
                            <div>
                                <div class="detail"><img style:width={eye.crop_width / window.devicePixelRatio + 'px'} src={'data:image/png;base64,' + eye.crop} alt={i ? 'Right eye' : 'Left eye'} /></div>
                                {i ? 'Right' : 'Left'} · {eye.sharpness.toFixed(2)}
                                {#if !frame.blink && eye.openness !== null && eye.openness < 0.16}<em>Possible blink</em>{/if}
                            </div>
                        {/each}
                    </div>
                {/if}
                <div class="tools">
                    <button disabled={saving} onclick={async () => { editing = !editing; marks = []; cursor = [.5,.5]; message = ''; await tick(); if (editing) editingButton?.focus(); }}>{editing ? 'Cancel' : 'Mark eyes'}</button>
                    {#if editing}
                        {marks.length ? 'Second eye' : 'First eye'} · Click or use arrows and Enter
                    {:else if frame.result.eyes}
                        <button disabled={saving} aria-pressed={frame.blink === 'open'} onclick={() => {frame.blink = 'open'; message = '';}}>Eyes open</button>
                        <button disabled={saving} aria-pressed={frame.blink === 'closed'} onclick={() => {frame.blink = 'closed'; message = '';}}>Blink</button>
                        {#if frame.blink || frame.result !== frame.automatic}
                            <button disabled={saving} onclick={() => {frame.result = frame.automatic; frame.blink = undefined; message = '';}}>Reset</button>
                        {/if}
                        <span>100% crops</span>
                    {/if}
                </div>
            {:else}
                <p>{frame.error || 'Waiting for this frame…'}
                    {#if frame.error}
                        <button disabled={saving} onclick={async () => {
                            const target = frame;
                            target.error = undefined;
                            try { target.result = await inspectEyes(target.id); target.automatic = target.result; }
                            catch (error) { target.error = String(error); }
                        }}>Retry</button>
                    {/if}
                </p>
            {/if}
        </section>
        <aside>
            <div class="caption">Ranked · unflagged first <span>↑ ↓</span></div>
            <div class="list">
                {#each analysis.ranked as row (row.frame.id)}
                    <button class:current={active === row.frame.index} aria-pressed={active === row.frame.index} disabled={saving}
                        onclick={() => select(row.frame.index)}>
                        {#if row.frame.result}<img src={'data:image/jpeg;base64,' + row.frame.result.preview} alt="" />{/if}
                        <span><b>{number(row.frame.index)} · {row.frame.name}</b>
                            <span class:warn={!row.eligible}>{row.status}</span>
                            {#if winner?.frame.index === row.frame.index}<strong>Suggested</strong>{/if}
                            {#if items[row.frame.index].selection?.decision === 'accept' || accepted.includes(row.frame.index)}<strong class="accepted">Accepted</strong>{/if}
                        </span>
                        <b>{row.score?.toFixed(2) ?? '—'}</b>
                    </button>
                {/each}
            </div>
        </aside>
    </div>
    <footer>
        <div role="status">{pending || message || 'The softer eye sets the score. Noise can raise it. Narrow lids can trigger a false blink.'}</div>
        {#if accepted.length}<button class="undo" disabled={saving} onclick={() => decide(true)}>Undo accept {number(accepted[accepted.length-1])}</button>{/if}
        <button class="accept" disabled={saving || editing || !analysis.complete || isAccepted} onclick={() => decide()}>{isAccepted ? 'Accepted' : 'Accept'} {number(active)}</button>
    </footer>
</dialog>

<style>
    dialog { margin: auto; width: min(1120px,96vw); height: min(860px,95vh); max-width: none; max-height: none; padding: 0; border: 1px solid var(--border); border-radius: var(--radius); background: var(--surface); color: var(--text); font: 13px/1.45 var(--font); }
    dialog[open] { display: flex; flex-direction: column; }
    dialog::backdrop { background: color-mix(in srgb,var(--bg) 84%,transparent); }
    header, footer, .summary, .caption, .tools { display: flex; align-items: center; gap: 12px; padding: 12px 16px; }
    header, .caption, footer { justify-content: space-between; }
    h2 { font-size: 16px; margin: 0 auto 0 0; }
    .summary, footer { border-top: 1px solid var(--border); }
    .summary { border-bottom: 1px solid var(--border); }
    button { font: inherit; background: var(--surface); color: var(--text); padding: 8px 12px; border: 1px solid var(--border); border-radius: var(--radius); cursor: pointer; }
    button:hover, button:focus-visible, .current { border-color: var(--blue); }
    button:disabled:not(.picture) { opacity: .6; cursor: default; }
    .current, .tools [aria-pressed=true] { background: color-mix(in srgb,var(--blue) 14%,var(--surface)); box-shadow: inset 3px 0 var(--blue); border-start-start-radius: 0; border-end-start-radius: 0; }
    .tools { flex-wrap: wrap; gap: 6px; }
    .cursor { border-color: var(--blue); border-style: dashed; }
    .list .accepted { color: var(--green); margin-left: 4px; }
    footer div { flex: 1; }
    .undo, .accept, .summary button { white-space: nowrap; }
    .summary button, .list strong { color: var(--blue); }
    .accept { color: var(--bg); background: var(--green); font-weight: bold; }
    .workspace { flex: 1; min-height: 0; display: grid; grid-template-columns: minmax(0,1fr) 32%; }
    section, aside { display: flex; flex-direction: column; min-height: 0; min-width: 0; }
    section { background: var(--bg); overflow: auto; }
    .caption span { flex-shrink: 0; }
    .photo { flex: 1; min-height: 160px; display: grid; place-items: center; container-type: size; }
    .picture { padding: 0; border: 0; position: relative; cursor: crosshair; }
    .picture:disabled { cursor: default; opacity: 1; }
    .picture img { display: block; max-width: 100cqw; max-height: 100cqh; }
    i { position: absolute; width: 18px; height: 18px; transform: translate(-50%,-50%); border-radius: 50%; border: 1px solid var(--orange); box-shadow: 0 0 0 1px var(--bg); pointer-events: none; }
    .crops { display: grid; grid-template-columns: 1fr 1fr; text-align: center; padding-top: 8px; }
    .detail { display: grid; place-items: center; justify-content: center; overflow: hidden; min-width: 0; }
    .crops > div { min-width: 0; }
    .detail img { max-width: none; }
    .warn, em { color: var(--orange); font-style: normal; }
    .list { overflow: auto; padding: 0 8px; }
    .list button { display: flex; align-items: center; gap: 12px; width: 100%; text-align: left; margin-bottom: 4px; }
    .list img { width: 52px; height: 64px; object-fit: cover; }
    .list span { display: block; flex: 1; min-width: 0; overflow-wrap: anywhere; }
    b { display: block; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
    p { margin: auto; padding: 16px; }
    @media (max-width: 760px) {
        .workspace { grid-template-columns: 1fr; grid-template-rows: minmax(0,1fr) 26%; }
        header, footer, .summary, .tools, .caption { padding: 6px 8px; gap: 6px; }
        .summary { flex-wrap: wrap; }
        .photo { min-height: 120px; }
        .detail { max-height: 110px; align-content: center; }
        dialog { font-size: 12px; }
    }
</style>
