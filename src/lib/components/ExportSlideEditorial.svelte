<script lang="ts">
	import type { Slide, ManifestDefaults, ExportTarget } from '$lib/export-types';

	let { slide, defaults, target, imageSrc }: {
		slide: Slide;
		defaults: ManifestDefaults;
		target: ExportTarget;
		imageSrc: string;
	} = $props();

	let focalX = $derived(slide.image.focal_point ? `${slide.image.focal_point.x * 100}%` : '50%');
	let focalY = $derived(slide.image.focal_point ? `${slide.image.focal_point.y * 100}%` : '50%');
</script>

<div
	class="editorial-slide"
	style:width="{target.width}px"
	style:height="{target.height}px"
	style:--page-scale={Math.min(target.width, target.height) / 1000}
	style:background={defaults.colors.background}
	style:color={defaults.colors.foreground}
	style:padding="{defaults.safe_area.top}px {defaults.safe_area.right}px {defaults.safe_area.bottom}px {defaults.safe_area.left}px"
>
	{#if slide.text.headline}
		<h1 class="headline">{slide.text.headline}</h1>
	{/if}

	{#if slide.text.headline}<div class="divider" style:background={defaults.colors.accent}></div>{/if}

	<div class="image-frame">
		<img
			src={imageSrc}
			alt={slide.metadata.alt || ''}
			style:object-position="{focalX} {focalY}"
		/>
	</div>

	{#if slide.text.body}
		<p class="body">{slide.text.body}</p>
	{/if}

	{#if slide.text.caption}
		<span class="caption">{slide.text.caption}</span>
	{/if}
</div>

<style>
	.editorial-slide {
		position: relative;
		overflow: hidden;
		display: flex;
		flex-direction: column;
		align-items: center;
		justify-content: center;
		gap: calc(18px * var(--page-scale));
		box-sizing: border-box;
	}

	.headline {
		font-family: var(--font-serif);
		font-size: calc(40px * var(--page-scale));
		font-weight: 700;
		line-height: 1.15;
		text-align: center;
		margin: 0;
		max-width: 90%;
		overflow-wrap:anywhere;
	}

	.divider {
		width: calc(55px * var(--page-scale));
		height: calc(1.5px * var(--page-scale));
		flex-shrink: 0;
		margin: 4px 0;
	}

	.image-frame {
		width: 88%;
		height: 70%;
		overflow: hidden;
		flex-shrink: 1;
		min-height: 0;
	}

	.image-frame img {
		width: 100%;
		height: 100%;
		object-fit: contain;
		display: block;
	}

	.body {
		font-family: var(--font-serif);
		font-size: calc(22px * var(--page-scale));
		font-weight: 400;
		line-height: 1.6;
		text-align: center;
		margin: 0;
		max-width: 85%;
		overflow-wrap:anywhere;
	}

	.caption {
		font-family: var(--font);
		font-size: calc(17px * var(--page-scale));
		font-weight: 400;
		letter-spacing: 0;
		opacity: 0.75;
		overflow-wrap:anywhere;
		max-width: 85%;
		text-align: center;
	}
</style>
