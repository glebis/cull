<script lang="ts">
    let { src, label, player = $bindable(), onended }: {
        src: string;
        label: string;
        player?: HTMLVideoElement;
        onended?: () => void;
    } = $props();

    let picker = $state<HTMLInputElement>();
    let file = $state.raw<File>();
    let problem = $state('');
    let trackUrl = $state('');

    // Reuse the player for playlist autoplay, never the previous clip's cues.
    $effect.pre(() => {
        void src;
        file = undefined;
        problem = '';
    });

    $effect(() => {
        if (!file) {
            trackUrl = '';
            return;
        }
        const url = URL.createObjectURL(file.slice(0, file.size, 'text/vtt'));
        trackUrl = url;
        return () => URL.revokeObjectURL(url);
    });

    import { workflowOwner,versionToken } from '$lib/workflow-mcp';
    import { tick } from 'svelte';
    const revisionFor=versionToken();
    const inspect=()=>{
        const track=player?.querySelector('track')?.track;
        return {revision:revisionFor(JSON.stringify([src,trackUrl,track?.mode])),loaded:!!file,
            mode:track?.mode??'none',cues:track?.cues?.length??0,problem};
    };
    workflowOwner(({captions:p})=>p && src && player?.isConnected ? async ()=>{
        if(p.action==='state')return inspect();
        if(!p.confirm || p.revision!==inspect().revision)throw Error('Player changed or unconfirmed');
        if(p.action==='load'){
            const data=p.vtt;
            if(!data||!/^WEBVTT(?:[ \t][^\r\n]*)?\r?\n/.test(data))throw Error('Expected inline WebVTT');
            // Parse before replacing the current local track. An invalid file must
            // not erase working subtitles.
            const candidate=new File([data],'captions.vtt',{type:'text/vtt'});
            const probe=document.createElement('video'),track=document.createElement('track');
            const url=URL.createObjectURL(candidate);
            try{
                await new Promise<void>((resolve,reject)=>{
                    const timer=setTimeout(()=>reject(Error('WebVTT timed out')),3000);
                    track.onload=()=>{clearTimeout(timer);if(track.track.cues?.length)resolve();else reject(Error('No valid cues'))};
                    track.onerror=()=>{clearTimeout(timer);reject(Error('Invalid WebVTT'))};
                    track.src=url;probe.append(track);track.track.mode='hidden';
                });
            } finally {track.remove();URL.revokeObjectURL(url)}
            if(!player?.isConnected||p.revision!==inspect().revision)throw Error('Player changed');
            problem='';file=candidate;
        }else if(p.action==='remove'){file=undefined;problem=''}
        else{
            const track=player?.querySelector('track')?.track;
            if(!track)throw Error('Load captions first');
            track.mode=p.action==='show'?'showing':'disabled';
        }
        await tick();
        if(p.action==='load'){
            for(let retry=0;retry<60 && file && !inspect().cues;retry++)await new Promise(r=>setTimeout(r,25));
            if(!player?.isConnected||!inspect().cues||inspect().mode!=='showing')throw Error('Check player and captions');
        }
        return inspect();
    } : undefined);
    function choose() {
        const next = picker?.files?.[0];
        if (picker) picker.value = '';
        if (!next) return;
        if (!/\.vtt$/i.test(next.name)) {
            problem = 'Choose a WebVTT (.vtt) file.';
            return;
        }
        problem = '';
        file = next;
    }

    // A prior Off choice in WebKit can leave the track disabled, so its
    // load event never fires. Selecting a file explicitly opts this track in.
    function enableLocalCaptions(element: HTMLTrackElement) {
        if (element.track) element.track.mode = 'showing';
    }

    function failed(track: HTMLTrackElement) {
        if (track.src !== trackUrl) return;
        file = undefined;
        problem = 'No captions loaded. Check the WebVTT file and try again.';
    }
</script>

<div class="video-box" hidden={!src}>
<!-- Svelte checks only unconditional track children. A missing file must not create an empty CC option. -->
<!-- svelte-ignore a11y_media_has_caption -->
<video controls playsinline preload={onended ? 'auto' : 'metadata'} bind:this={player}
    src={src || undefined} hidden={!src} {onended} aria-label={label}>
    {#if trackUrl}
        {#key trackUrl}
            <track kind="captions" label="Local captions" src={trackUrl} use:enableLocalCaptions
                onload={(e) => {
                    const track = e.currentTarget as HTMLTrackElement;
                    if (!track.track.cues?.length) failed(track);
                }}
                onerror={(e) => failed(e.currentTarget as HTMLTrackElement)} />
        {/key}
    {/if}
</video>
</div>
{#if src}
    <div class="captions">
        {#key src}
            <input hidden type="file" accept=".vtt,text/vtt" bind:this={picker} onchange={choose} />
        {/key}
        <button type="button" title="Load WebVTT captions for this preview only"
            onclick={() => { player?.pause(); picker?.click(); }}>{file ? 'Replace captions' : 'Load captions'}</button>
        {#if file}
            <button type="button" onclick={() => { file = undefined; problem = ''; }}>Remove captions</button>
            <span>Preview only</span>
        {/if}
        {#if problem}<span role="alert">{problem}</span>{/if}
    </div>
{/if}

<style>
    video { display:block; width:100%; object-fit:contain; max-height:36vh; margin-top:8px }
    video[hidden] { display:none }
    /* Let the grid size a non-replaced box. WebKit otherwise uses the
       intrinsic movie height and can cover adjacent controls. */
    :global(.playlist-stage) .video-box { grid-area:1 / 1; position:relative; place-self:stretch; min-height:0; overflow:hidden }
    :global(.playlist-stage) .captions { grid-area:2 / 1; padding:6px 12px; justify-content:center }
    :global(.playlist-stage) video { position:absolute; inset:0; margin:0; max-height:100%; height:100%; min-height:0 }
    .captions { display:flex; gap:8px; align-items:center; flex-wrap:wrap; color:var(--text-secondary); font-size:12px }
    button { background:transparent; color:var(--blue); border:0; font:inherit; cursor:pointer; padding:6px 4px }
    button:hover { text-decoration:underline }
</style>
