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
