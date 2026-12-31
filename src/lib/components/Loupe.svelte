<script lang="ts">
    import { observeFrameSize } from '$lib/frame-resize';
    import { loupePdfPage } from '$lib/preview-display-store';
    import Develop from './Develop.svelte';
    let resumeSensor = $state(0);
    function closeDevelop() {
        developing=false;
        handoff=null;
        if(isRaf && !activeRaf) resumeSensor++;
    }
    let developing = $state(false);
    // Prepare the process-wide Apple filter while Loupe decodes this same RAF.
    // Wait longer than the sensor request's 120 ms debounce to skip fast navigation.
    $effect(()=>{
        const id=isRaf?image?.image.id:undefined;
        if(!id||!image?.path||developing||!navigator.userAgent.includes('Macintosh')||!('__TAURI_INTERNALS__' in window))return;
        let lens=true;
        try {
            const preference=JSON.parse(localStorage.getItem('develop.renderer.v1')||'{}');
            if(preference.route==='compat')return;
            lens=preference.lens!==false;
        }catch{return}
        const timer=setTimeout(()=>{
            if(!activeRafError)void invoke('develop_source',{imageId:id,route:'prepare',lens}).catch(()=>{});
        },300);
        return ()=>clearTimeout(timer);
    });
    let handoff=$state.raw<{id:string,element:HTMLImageElement}|null>(null);
    import { workflowOwner } from '$lib/workflow-mcp';
    workflowOwner(({develop:p})=>p?.action==='open' && p.image_id===image?.image.id ? ()=>{
        if(cropMode || !(isRaf || /^jpe?g$/i.test(format)))throw Error('Develop is unavailable');
        if(!developing)openDevelop();
        return {image_id:p.image_id,opening:true};
    } : undefined);
    function openDevelop(){
        if(!image)return;
        handoff=!shouldBlur&&imgEl?.complete&&imgEl.naturalWidth&&imgEl.currentSrc===imgEl.src
            ?{id:image.image.id,element:imgEl}:null;
        developing=true;
    }
    import { convertFileSrc, invoke } from '@tauri-apps/api/core';
    import { onMount, tick, untrack } from 'svelte';
    import { allowsNativeTextMenu, insideOpenMenu } from '$lib/context-menu-coordinator';
    import ContextMenu from './ContextMenu.svelte';
    import PromptResubmitDialog from './PromptResubmitDialog.svelte';
    import { images, focusedIndex, focusedImage, showLoupeHistogram, loupeScale, loupePanX, loupePanY, loupeZoomRequest, navigateBack, showDetectionBoxes, showDetectionInspector, nsfwMode, showToast, selectedIds, shortlistIds } from '$lib/stores';
    import {
        getDetections,
        getVisionMetadata,
        cropImage,
        getImagesByIds,
        getImageFileBytes,
        getRafSensorPreview,
        getGenerationRun,
        getImageHistogram,
        isRawFormat,
        renderPdfPage,
        getMediaAssetForImage,
        listPdfPages,
    } from '$lib/api';
    import type { Detection, GenerationRun, ImageHistogram, ImageWithFile, MediaAsset, PdfPage } from '$lib/api';
    import { parseRafSensorPreview } from '$lib/raf-sensor-preview';
    import { focusImagePath } from '$lib/transform-results';
    import {
        clientToImagePoint,
        chooseLoupeImagePath,
        chooseLoupeDisplayPath,
        cropRectFromImagePoints,
        cropSelectionPercentFromImagePoints,
        moveCropRect,
        resizeCropRectFromHandle
    } from '$lib/view-utils';
    import type { CropPoint, CropRect, CropResizeHandle } from '$lib/view-utils';
    import { recordImageLoadFailure } from '$lib/diagnostics';
    import { histogramExposureWarnings, histogramPolyline } from '$lib/histogram-utils';
    import { classifySwipe, wheelGestureIntent } from '$lib/gesture-interactions';
    import { clampFloatingPosition } from '$lib/floating-position';
    import {
        LOUPE_NATURAL_ZOOM_PRESETS,
        clampLoupePan,
        computeLoupeActualSizeScale,
        computeLoupeFocalZoom,
        computeLoupeFitSize,
        computeLoupeNaturalScale,
        computeLoupeViewportScaleForNaturalScale,
        nextLoupeNaturalZoomPreset,
    } from '$lib/loupe-transform';

    let dragging = $state(false);
    let dragStartX = $state(0);
    let dragStartY = $state(0);
    let panStartX = $state(0);
    let panStartY = $state(0);
    let loupeEl: HTMLDivElement | undefined = $state();
    let imageFrameEl: HTMLDivElement | undefined = $state();
    let loupeViewportWidth = $state(0);
    let loupeViewportHeight = $state(0);
    type LoupeViewSize = { mode: 'fit' } | { mode: 'natural'; scale: number };
    let loupeViewSize = $state<LoupeViewSize>({ mode: 'fit' });

    let image = $derived($focusedImage);
    let isRaw = $derived(isRawFormat(image?.image.format ?? ''));
    let isRaf = $derived(image?.image.format.toLowerCase() === 'raf');
    let rafPreview = $state<{ id: string; path: string; src: string; width: number; height: number } | null>(null);
    let activeRaf = $derived(rafPreview && rafPreview.id === image?.image.id && rafPreview.path === image?.path
        ? rafPreview : null);
    let rafError = $state<{ id: string; path: string; message: string } | null>(null);
    let activeRafError = $derived(rafError && rafError.id === image?.image.id && rafError.path === image?.path
        ? rafError.message : null);
    let sourceLoadFailed = $state(false);
    let mediaAsset = $state<MediaAsset | null>(null);
    let pdfPages = $state<PdfPage[]>([]);
    let pdfPageIndex = $state(0);
    // Request identity must not be reactive: the PDF effect increments it.
    // A rune here makes the effect depend on its own write and loop forever.
    let pdfLookupSeq = 0;
    let isPdf = $derived(image?.image.format.toLowerCase() === 'pdf');
    let filename = $derived(image?.path.split('/').pop() ?? '');
    let dimensions = $derived(image ? `${activeRaf?.width ?? image.image.width}x${activeRaf?.height ?? image.image.height}` : '');
    let pdfPage = $derived(isPdf ? pdfPages[pdfPageIndex] : undefined);
    $effect(() => {
        const id = image?.image.id;
        loupePdfPage.set(id && pdfPage && mediaAsset?.primary_image_id === id
            ? { imageId: id, index: pdfPage.page_index } : null);
    });
    // PDF points are 1/72 inch, CSS pixels 1/96. Zoom is independent of raster DPI.
    let displaySize = $derived(pdfPage?.width_points && pdfPage.height_points
        ? { width: pdfPage.width_points * 96 / 72, height: pdfPage.height_points * 96 / 72 }
        : { width: activeRaf?.width ?? image?.image.width ?? 0, height: activeRaf?.height ?? image?.image.height ?? 0 });
    let pdfDimensionLabel = $derived(pdfPage?.width_points && pdfPage.height_points
        ? `${Math.round(pdfPage.width_points)} × ${Math.round(pdfPage.height_points)} pt` : null);
    let pdfRaster = $state<{ id: string; url: string } | null>(null);
    let pdfError = $state('');
    let pdfLookupPending = $state(false);
    let heldStyle = $state('');
    // Keep the last decoded page at its own size until the next one is ready.
    let holdingPdf = $derived(isPdf && !!pdfRaster && (pdfLookupPending ||
        (!!pdfPage && pdfRaster.id !== pdfPage.id && !pdfError)));
    let pdfSrc = $derived(isPdf && pdfRaster && (holdingPdf || pdfRaster.id === pdfPage?.id)
        ? pdfRaster.url : '');
    let infoDimensions = $derived(pdfDimensionLabel || dimensions);
    let pdfPageCount = $derived(pdfPages.length || (mediaAsset?.page_count ?? 0));
    let pdfCurrentPageLabel = $derived(
        isPdf && pdfPageCount > 0 ? `Page ${pdfPageIndex + 1}/${pdfPageCount}` : null
    );
    let previewPath = $derived(
        image
            ? chooseLoupeImagePathWithPdf(
                image,
                isRaw,
                sourceLoadFailed,
                isPdf,
                pdfPages,
                pdfPageIndex
            )
            : null
    );
    let blobSrc = $state('');
    let activeBlobUrl = '';
    let blobRequestSeq = 0;
    let displayPath = $derived(chooseLoupeDisplayPath(image, previewPath));
    let src = $derived(pdfSrc || activeRaf?.src || blobSrc || (displayPath ? convertFileSrc(displayPath) : ''));
    let format = $derived(image?.image.format ?? '');
    const normalizedType = (type: string) => type.toLowerCase().replace(/^jpeg$/, 'jpg').replace(/^tiff$/, 'tif');
    const extension = $derived(filename.match(/^.+\.([^.]+)$/)?.[1] ?? '');
    const showFormat = $derived(format && normalizedType(extension) !== normalizedType(format));
    let rating = $derived(image?.selection?.star_rating ?? 0);
    let decision = $derived(image?.selection?.decision ?? 'undecided');
    let naturalZoomScale = $derived(
        image
            ? computeLoupeNaturalScale(
                { width: loupeViewportWidth, height: loupeViewportHeight },
                displaySize,
                $loupeScale,
            )
            : 1
    );
    let zoomLabel = $derived(`${Math.round(naturalZoomScale * 100)}%`);
    let fittedImageSize = $derived(
        image
            ? computeLoupeFitSize(
                { width: loupeViewportWidth, height: loupeViewportHeight },
                displaySize,
            )
            : { width: 0, height: 0 }
    );
    // Quantize raster requests so continuous gestures can reuse the current page.
    let pdfEdge = $derived(Math.min(4096, Math.max(1024, Math.ceil(
        Math.max(fittedImageSize.width, fittedImageSize.height) * $loupeScale *
        (typeof window === 'undefined' ? 1 : window.devicePixelRatio || 1) / 512
    ) * 512)));
    $effect(() => {
        const page = pdfPage;
        const edge = pdfEdge;
        if (!page || typeof window === 'undefined' || !('__TAURI_INTERNALS__' in window)) return;
        let cancelled = false;
        pdfError = '';
        const resizing = untrack(() => pdfRaster?.id === page.id);
        const timer = setTimeout(async () => {
            let url = '';
            try {
                const bytes = await renderPdfPage(page.media_asset_id, page.page_index, edge);
                if (cancelled) return;
                url = URL.createObjectURL(new Blob([bytes], { type: 'image/png' }));
                const decoded = new Image();
                decoded.src = url;
                await decoded.decode();
                if (cancelled) return;
                const previous = pdfRaster;
                pdfRaster = { id: page.id, url };
                if (previous) void tick().then(() => URL.revokeObjectURL(previous.url));
                url = '';
            } catch {
                if (cancelled) return;
                pdfError = 'Page unavailable';
                if (pdfRaster && pdfRaster.id !== page.id) {
                    URL.revokeObjectURL(pdfRaster.url);
                    pdfRaster = null;
                }
            } finally {
                if (url) URL.revokeObjectURL(url);
            }
        }, resizing ? 65 : 16);
        return () => { cancelled = true; clearTimeout(timer); };
    });
    $effect(() => {
        if (!isPdf) return;
        return () => {
            if (pdfRaster) URL.revokeObjectURL(pdfRaster.url);
            pdfRaster = null;
        };
    });
    let imageTransformStyle = $derived([
        fittedImageSize.width > 0 && fittedImageSize.height > 0
            ? `width: ${fittedImageSize.width}px; height: ${fittedImageSize.height}px`
            : '',
        `transform: scale(${$loupeScale}) translate(${$loupePanX / $loupeScale}px, ${$loupePanY / $loupeScale}px)`,
    ].filter(Boolean).join('; '));
    $effect(() => {
        if (pdfSrc && !holdingPdf) heldStyle = imageTransformStyle;
    });
    let overlayTransformStyle = $derived(
        `transform: scale(${$loupeScale}) translate(${$loupePanX / $loupeScale}px, ${$loupePanY / $loupeScale}px);`
    );

    const SOURCE_DISPLAY: Record<string, string> = {
        gpt_image_2: 'GPT-image-2',
        dalle_3: 'DALL-E 3',
        dalle: 'DALL-E',
        openai: 'OpenAI',
        stable_diffusion: 'Stable Diffusion',
        comfyui: 'ComfyUI',
        midjourney: 'Midjourney',
        nanobanana: 'Nanobanana',
    };
    const MIN_CROP_SIZE = 10;
    const CROP_HANDLES: CropResizeHandle[] = ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w'];

    type CropDragState =
        | { type: 'draw'; anchor: CropPoint }
        | { type: 'move'; startPointer: CropPoint; startRect: CropRect }
        | { type: 'resize'; handle: CropResizeHandle; startRect: CropRect };

    let sourceDisplay = $derived(image?.source_label ? SOURCE_DISPLAY[image.source_label] ?? image.source_label : null);

    let generationRun = $state<GenerationRun | null>(null);
    let histogram = $state<ImageHistogram | null>(null);
    let histogramRequestSeq = 0;

    let prompt = $derived(generationRun?.prompt ?? image?.image.ai_prompt ?? null);
    let genModel = $derived(generationRun?.model ?? null);
    let genProvider = $derived(generationRun?.provider ?? null);
    let genSeed = $derived(generationRun?.seed ?? null);
    let promptExpanded = $state(false);
    let resubmitVisible = $state(false);
    let promptTruncated = $derived(prompt && prompt.length > 80 ? prompt.slice(0, 80) + '…' : prompt);
    let histogramWarnings = $derived(histogram ? histogramExposureWarnings(histogram) : {
        clippedShadows: false,
        clippedHighlights: false,
    });
    let histogramLumaPoints = $derived(histogram ? histogramPolyline(histogram.luma, 48) : '');
    let histogramRedPoints = $derived(histogram ? histogramPolyline(histogram.red, 48) : '');
    let histogramGreenPoints = $derived(histogram ? histogramPolyline(histogram.green, 48) : '');
    let histogramBluePoints = $derived(histogram ? histogramPolyline(histogram.blue, 48) : '');
    let histogramSourceLabel = $derived(
        histogram?.source === 'thumbnail'
            ? 'Source: thumbnail preview'
            : histogram?.source === 'original'
                ? 'Source: original image'
                : ''
    );

    let detections = $state<Detection[]>([]);
    let nsfwDetections = $state<Detection[]>([]);
    let detectionsLoaded = $state(false);
    let isNsfw = $derived(nsfwDetections.length > 0);
    let spaceHeld = $state(false);
    let imgEl: HTMLImageElement | undefined = $state();
    let visionMeta = $state<[string, string, string][]>([]);
    let hideOverlays = $state(false);
    let toastDecision = $state<string | null>(null);
    let toastKey = $state(0);
    let wheelSwipeX = 0;
    let wheelSwipeY = 0;
    let wheelSwipeResetTimer: ReturnType<typeof setTimeout> | null = null;
    let lastWheelNavigationAt = 0;

    let prevDecision = $state('');
    let prevImageIdForToast = $state('');
    $effect(() => {
        const d = decision;
        const id = image?.image.id ?? '';
        if (id !== prevImageIdForToast) {
            prevImageIdForToast = id;
            prevDecision = d;
            return;
        }
        if (d !== prevDecision && prevDecision !== '' && d !== 'undecided') {
            toastDecision = d;
            toastKey++;
            setTimeout(() => { toastDecision = null; }, 800);
        }
        prevDecision = d;
    });

    $effect(() => {
        const el = imageFrameEl ?? loupeEl;
        if (!el) return;
        const target = el;

        function updateLoupeViewport() {
            const rect = target.getBoundingClientRect();
            loupeViewportWidth = rect.width;
            loupeViewportHeight = rect.height;
        }

        updateLoupeViewport();
        return observeFrameSize(target, updateLoupeViewport);
    });

    onMount(() => {
        function toggleOverlays() { hideOverlays = !hideOverlays; }
        window.addEventListener('toggle-loupe-overlays', toggleOverlays);

        function handleImageUpdated() {
            if (imgEl) {
                const currentSrc = imgEl.src;
                imgEl.src = '';
                imgEl.src = currentSrc + '?t=' + Date.now();
            }
            const img = image;
            if (img) {
                getImagesByIds([img.image.id]).then(updated => {
                    if (updated.length > 0) {
                        images.update(all => all.map(i => i.image.id === img.image.id ? updated[0] : i));
                    }
                }).catch(() => {});
            }
        }
        window.addEventListener('image-updated', handleImageUpdated);
        window.addEventListener('enter-crop-mode', enterCropMode);
        window.addEventListener('loupe-pdf-page-prev', handlePdfPagePrev);
        window.addEventListener('loupe-pdf-page-next', handlePdfPageNext);
        window.addEventListener('loupe-pdf-request', handlePdfRequest);

        return () => {
            loupePdfPage.set(null);
            clearBlobSrc();
            window.removeEventListener('toggle-loupe-overlays', toggleOverlays);
            window.removeEventListener('image-updated', handleImageUpdated);
            window.removeEventListener('enter-crop-mode', enterCropMode);
            window.removeEventListener('loupe-pdf-page-prev', handlePdfPagePrev);
            window.removeEventListener('loupe-pdf-page-next', handlePdfPageNext);
            window.removeEventListener('loupe-pdf-request', handlePdfRequest);
        };
    });

    function clearBlobSrc() {
        if (activeBlobUrl) {
            URL.revokeObjectURL(activeBlobUrl);
            activeBlobUrl = '';
        }
        blobSrc = '';
    }

    $effect(() => {
        const current = image;
        const currentPreviewPath = previewPath;
        const currentIsPdf = isPdf;
        const currentIsRaw = isRaw;
        const failed = sourceLoadFailed;
        const seq = ++blobRequestSeq;

        clearBlobSrc();

        if (!current || !currentPreviewPath || currentIsPdf || currentIsRaw || failed || currentPreviewPath !== current.path) {
            return;
        }

        let revoked = false;
        getImageFileBytes(current.image.id).then(payload => {
            if (seq !== blobRequestSeq || revoked || image?.image.id !== current.image.id) return;
            const bytes = new Uint8Array(payload.bytes);
            const url = URL.createObjectURL(new Blob([bytes], { type: payload.mime_type || 'application/octet-stream' }));
            activeBlobUrl = url;
            blobSrc = url;
        }).catch(() => {
            if (seq === blobRequestSeq && !revoked && image?.image.id === current.image.id) {
                sourceLoadFailed = true;
            }
        });

        return () => {
            revoked = true;
        };
    });

    $effect(() => {
        const id = image?.image.id;
        const path = image?.path;
        if (!isRaf || !id || !path) return;
        let cancelled = false;
        let url: string | null = null;
        rafError = null;
        void resumeSensor;
        // Don't start a full RAW decode for every image during fast keyboard culling.
        const timer = setTimeout(async () => {
            try {
                if (developing) return;
                const payload = await getRafSensorPreview(id);
                if (cancelled) return;
                const { width, height, image: blob } = parseRafSensorPreview(payload);
                url = URL.createObjectURL(blob);
                const decoded = new Image();
                decoded.src = url;
                if (decoded.decode) await decoded.decode();
                if (cancelled) return;
                rafPreview = { id, path, src: url, width, height };
                if (loupeViewSize.mode === 'natural') {
                    applyLoupeNaturalScale(loupeViewSize.scale);
                }
            } catch (error) {
                if (!cancelled) rafError = { id, path, message: String(error) };
            }
        }, 120);
        return () => {
            cancelled = true;
            clearTimeout(timer);
            if (url) URL.revokeObjectURL(url);
            rafPreview = null;
        };
    });

    $effect(() => {
        const id = image?.image.id;
        if (!id) {
            detections = [];
            nsfwDetections = [];
            detectionsLoaded = false;
            visionMeta = [];
            generationRun = null;
            return;
        }
        detectionsLoaded = false;
        getDetections(id).then(dets => {
            detections = dets.filter(d => !d.class_name.includes('EXPOSED') && !d.class_name.includes('COVERED') && !d.class_name.includes('FACE_') && !d.class_name.includes('BELLY') && !d.class_name.includes('FEET') && !d.class_name.includes('ARMPITS') && !d.class_name.includes('ANUS') && !d.class_name.includes('BUTTOCKS') && !d.class_name.includes('BREAST') && !d.class_name.includes('GENITALIA'));
            nsfwDetections = dets.filter(d => d.class_name.includes('EXPOSED'));
            detectionsLoaded = true;
        }).catch(() => { detections = []; nsfwDetections = []; detectionsLoaded = true; });
        getVisionMetadata(id).then(m => { visionMeta = m; }).catch(() => { visionMeta = []; });
        getGenerationRun(id).then(r => { generationRun = r; }).catch(() => { generationRun = null; });
    });

    $effect(() => {
        const id = image?.image.id;
        const visible = $showLoupeHistogram;
        const seq = ++histogramRequestSeq;
        histogram = null;
        if (!id || !visible) return;

        getImageHistogram(id).then(h => {
            if (histogramRequestSeq === seq && image?.image.id === id && $showLoupeHistogram) histogram = h;
        }).catch(() => {
            if (histogramRequestSeq === seq && image?.image.id === id) histogram = null;
        });
    });

    function chooseLoupeImagePathWithPdf(
        currentImage: ImageWithFile | null,
        currentIsRaw: boolean,
        failedToLoad: boolean,
        currentIsPdf: boolean,
        pages: PdfPage[],
        pageIndex: number,
    ): string | null {
        if (!currentImage) return null;

        if (currentIsPdf) {
            if (!failedToLoad && pages.length > 0) {
                const clampedIndex = Math.max(0, Math.min(pageIndex, pages.length - 1));
                const page = pages[clampedIndex];
                if (!page) return null;

                if (page.preview_path) {
                    return page.preview_path;
                }

                if (page.thumbnail_path) {
                    return page.thumbnail_path;
                }
            }

            return pageIndex === 0 ? currentImage.thumbnail_path : null;
        }

        return safeChooseLoupeImagePath(currentImage, currentIsRaw, failedToLoad);
    }

    function safeChooseLoupeImagePath(
        currentImage: ImageWithFile | null,
        currentIsRaw: boolean,
        failedToLoad: boolean,
    ): string | null {
        if (!currentImage) return null;
        return chooseLoupeImagePath(currentImage, currentIsRaw, failedToLoad);
    }

    let shouldBlur = $derived(
        $nsfwMode === 'blur' && !spaceHeld && detectionsLoaded && isNsfw
    );

    function handleSpaceDown(e: KeyboardEvent) {
        if (e.code === 'Space' && isNsfw && $nsfwMode === 'blur') {
            e.preventDefault();
            spaceHeld = true;
        }
    }
    function handleSpaceUp(e: KeyboardEvent) {
        if (e.code === 'Space') spaceHeld = false;
    }

    let pdfImageId = $derived(isPdf ? image?.image.id : undefined);
    $effect(() => {
        const imageId = pdfImageId;
        if (!imageId) {
            pdfLookupSeq += 1;
            pdfLookupPending = false;
            mediaAsset = null;
            pdfPages = [];
            pdfPageIndex = 0;
            return;
        }

        const seq = ++pdfLookupSeq;
        pdfLookupPending = true;
        pdfError = '';
        mediaAsset = null;
        pdfPages = [];
        pdfPageIndex = 0;

        getMediaAssetForImage(imageId).then(asset => {
            if (seq !== pdfLookupSeq || image?.image.id !== imageId) return;
            if (!asset) return;
            return listPdfPages(asset.id).then(pages => {
                if (seq === pdfLookupSeq && image?.image.id === imageId) mediaAsset = asset;
                return pages;
            });
        }).then(pages => {
            if (!pages) return;
            if (seq !== pdfLookupSeq || image?.image.id !== imageId) return;
            pdfPages = pages;
            pdfPageIndex = 0;
        }).catch(() => {
            if (seq === pdfLookupSeq && image?.image.id === imageId) {
                pdfPages = [];
                pdfPageIndex = 0;
            }
        }).finally(() => {
            if (seq === pdfLookupSeq) pdfLookupPending = false;
        });
    });

    function hasPdfPages() {
        return isPdf && pdfPageCount > 0;
    }

    function clampPdfPageIndex(nextIndex: number) {
        if (!hasPdfPages()) return 0;
        return Math.max(0, Math.min(nextIndex, pdfPageCount - 1));
    }

    function setPdfPage(delta: number) {
        if (!hasPdfPages()) {
            return;
        }

        const clamped = clampPdfPageIndex(pdfPageIndex + delta);
        if (clamped === pdfPageIndex) {
            return;
        }

        pdfPageIndex = clamped;
        sourceLoadFailed = false;
        loupePanX.set(0);
        loupePanY.set(0);
    }

    function handlePdfRequest(event: Event) {
        const change = (event as CustomEvent<import('$lib/presentation-mcp').PageChange>).detail;
        const id = image?.image.id;
        if (!id || !pdfPage || mediaAsset?.primary_image_id !== id || (change.image_id && change.image_id !== id)) return;
        if (change.action === 'select') {
            if (!change.page || change.page > pdfPageCount) return;
            setPdfPage(change.page - 1 - pdfPageIndex);
        } else if (change.action === 'next' || change.action === 'previous') {
            setPdfPage(change.action === 'next' ? 1 : -1);
        }
        change.result = {image_id: id, page: pdfPageIndex + 1, page_count: pdfPageCount};
    }

    function handlePdfPagePrev() {
        if (!isPdf) return;
        setPdfPage(-1);
    }

    function handlePdfPageNext() {
        if (!isPdf) return;
        setPdfPage(1);
    }

    // Reset pan on image changes while preserving the user's chosen view size.
    let prevImageId = $state('');
    $effect(() => {
        const id = pdfPage?.id ?? image?.image.id ?? '';
        if (id !== prevImageId) {
            prevImageId = id;
            sourceLoadFailed = false;
            if (loupeViewSize.mode === 'fit') {
                applyLoupeTransform({ scale: 1, panX: 0, panY: 0 });
            } else {
                applyLoupeNaturalScale(loupeViewSize.scale, true);
            }
        }
    });

    type ZoomMenuState = {
        visible: boolean;
        x: number;
        y: number;
        anchorX: number;
        anchorY: number;
    };

    let zoomMenu = $state<ZoomMenuState>({ visible: false, x: 0, y: 0, anchorX: 0, anchorY: 0 });
    let zoomMenuEl: HTMLDivElement | undefined = $state();

    $effect(() => {
        if (!zoomMenu.visible) return;

        function closeOnOutsideClick(e: MouseEvent) {
            if (zoomMenuEl?.contains(e.target as Node)) return;
            closeZoomMenu();
        }

        function closeOnEscape(e: KeyboardEvent) {
            if (e.key === 'Escape') {
                e.preventDefault();
                closeZoomMenu();
            }
        }

        function replaceOnResize() {
            void placeZoomMenu();
        }

        window.addEventListener('click', closeOnOutsideClick);
        window.addEventListener('keydown', closeOnEscape);
        window.addEventListener('resize', replaceOnResize);
        return () => {
            window.removeEventListener('click', closeOnOutsideClick);
            window.removeEventListener('keydown', closeOnEscape);
            window.removeEventListener('resize', replaceOnResize);
        };
    });

    $effect(() => {
        if (!zoomMenu.visible || !zoomMenuEl) return;
        void placeZoomMenu();
    });

    async function placeZoomMenu() {
        await tick();
        if (!zoomMenu.visible || !zoomMenuEl) return;

        const rect = zoomMenuEl.getBoundingClientRect();
        const next = clampFloatingPosition(
            { x: zoomMenu.anchorX, y: zoomMenu.anchorY - rect.height - 6 },
            { width: rect.width, height: rect.height },
            { width: window.innerWidth, height: window.innerHeight },
        );

        if (Math.round(next.x) === Math.round(zoomMenu.x) && Math.round(next.y) === Math.round(zoomMenu.y)) {
            return;
        }

        zoomMenu = { ...zoomMenu, x: next.x, y: next.y };
    }

    function openZoomMenu(e: MouseEvent) {
        e.preventDefault();
        e.stopPropagation();
        const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
        zoomMenu = {
            visible: true,
            x: rect.left,
            y: rect.top,
            anchorX: rect.left,
            anchorY: rect.top,
        };
        void placeZoomMenu();
    }

    function closeZoomMenu() {
        zoomMenu = { ...zoomMenu, visible: false };
    }

    function currentLoupeViewport() {
        if (loupeViewportWidth > 0 && loupeViewportHeight > 0) {
            return { width: loupeViewportWidth, height: loupeViewportHeight };
        }

        const rect = (imageFrameEl ?? loupeEl)?.getBoundingClientRect();
        return {
            width: rect?.width ?? 0,
            height: rect?.height ?? 0,
        };
    }

    function currentImageSize() {
        if (!image) return null;
        return displaySize;
    }

    function applyLoupeNaturalScale(naturalScale: number, resetPan = false) {
        const imageSize = currentImageSize();
        if (!imageSize) return;

        const viewport = currentLoupeViewport();
        const scale = computeLoupeViewportScaleForNaturalScale(viewport, imageSize, naturalScale);
        loupeViewSize = { mode: 'natural', scale: naturalScale };
        applyLoupeTransform(clampLoupePan(
            { scale, panX: resetPan ? 0 : $loupePanX, panY: resetPan ? 0 : $loupePanY },
            viewport,
            imageSize,
        ));
    }

    function applyLoupeZoomStep(direction: 1 | -1) {
        const imageSize = currentImageSize();
        if (!imageSize) return;

        const viewport = currentLoupeViewport();
        const current = computeLoupeNaturalScale(viewport, imageSize, $loupeScale);
        const fit = computeLoupeNaturalScale(viewport, imageSize, 1);
        const next = nextLoupeNaturalZoomPreset(current, direction, fit);
        if (next === fit) selectFitIn();
        else if (next !== current) applyLoupeNaturalScale(next);
    }

    function selectZoomPreset(scale: number) {
        applyLoupeNaturalScale(scale, scale === 1);
        closeZoomMenu();
    }

    function selectFitIn() {
        loupeViewSize = { mode: 'fit' };
        applyLoupeTransform({ scale: 1, panX: 0, panY: 0 });
        closeZoomMenu();
    }

    function handleImageError() {
        const current = image;
        if (!current) return;

        if (activeRaf) {
            URL.revokeObjectURL(activeRaf.src);
            rafPreview = null;
            rafError = { id: current.image.id, path: current.path, message: 'Cannot display the sensor render' };
            return;
        }

        const currentPath = chooseLoupeImagePathWithPdf(current, isRaw, sourceLoadFailed, isPdf, pdfPages, pdfPageIndex);
        const thumbnailWasShown = !!current.thumbnail_path && currentPath === current.thumbnail_path;
        const canFallbackToThumbnail = current.thumbnail_path !== null && currentPath !== current.thumbnail_path;
        recordImageLoadFailure({
            view: 'loupe',
            image: current,
            assetKind: thumbnailWasShown ? 'thumbnail' : 'source',
            errorKind: 'img_onerror',
            fallbackUsed: canFallbackToThumbnail || sourceLoadFailed,
            fallbackSucceeded: sourceLoadFailed ? false : null,
            phase: thumbnailWasShown ? 'thumbnail' : 'source',
        });

        if (canFallbackToThumbnail) {
            sourceLoadFailed = true;
        }
    }

    function handleWheel(e: WheelEvent) {
        if (!image || cropMode) return;
        const surfaceRect = loupeEl?.getBoundingClientRect();
        if (!surfaceRect) return;
        const intent = wheelGestureIntent({
            surface: 'loupe',
            deltaX: e.deltaX,
            deltaY: e.deltaY,
            deltaMode: e.deltaMode,
            clientX: e.clientX,
            clientY: e.clientY,
            ctrlKey: e.ctrlKey,
            metaKey: e.metaKey,
            altKey: e.altKey,
            shiftKey: e.shiftKey,
            viewportHeight: surfaceRect.height,
            target: e.target,
        });
        if (!intent) return;

        if (intent.type === 'zoom') {
            e.preventDefault();
            const imageSize = displaySize;
            const viewport = currentLoupeViewport();
            const rect = (imageFrameEl ?? loupeEl)?.getBoundingClientRect() ?? surfaceRect;
            const next = computeLoupeFocalZoom(
                { scale: $loupeScale, panX: $loupePanX, panY: $loupePanY },
                viewport,
                imageSize,
                { x: e.clientX - rect.left, y: e.clientY - rect.top },
                intent.factor,
            );
            if (next.scale === 1 || ($loupeScale > 1 && next.scale < 1)) {
                selectFitIn();
            } else {
                loupeViewSize = {
                    mode: 'natural',
                    scale: computeLoupeNaturalScale(viewport, imageSize, next.scale),
                };
                applyLoupeTransform(next);
            }
            resetWheelSwipe();
            return;
        }

        if (intent.type !== 'pan') return;

        if ($loupeScale > 1) {
            e.preventDefault();
            const viewport = currentLoupeViewport();
            const next = clampLoupePan(
                {
                    scale: $loupeScale,
                    panX: $loupePanX - intent.deltaX,
                    panY: $loupePanY - intent.deltaY,
                },
                viewport,
                displaySize,
            );
            applyLoupeTransform(next);
            resetWheelSwipe();
            return;
        }

        wheelSwipeX += intent.deltaX;
        wheelSwipeY += intent.deltaY;
        scheduleWheelSwipeReset();
        const direction = classifySwipe({ deltaX: wheelSwipeX, deltaY: wheelSwipeY });
        const now = Date.now();
        if (!direction || now - lastWheelNavigationAt < 250) return;
        e.preventDefault();
        lastWheelNavigationAt = now;
        resetWheelSwipe();
        moveLoupeFocus(direction === 'next' ? 1 : -1);
    }

    function applyLoupeTransform(transform: { scale: number; panX: number; panY: number }) {
        loupeScale.set(transform.scale);
        if (transform.scale <= 1) {
            loupePanX.set(0);
            loupePanY.set(0);
            return;
        }
        loupePanX.set(transform.panX);
        loupePanY.set(transform.panY);
    }

    let handledZoomRequestId = $state(0);
    $effect(() => {
        const request = $loupeZoomRequest;
        if (!request || request.id === handledZoomRequestId) return;

        if (request.mode === 'fit-in') {
            handledZoomRequestId = request.id;
            loupeViewSize = { mode: 'fit' };
            applyLoupeTransform({ scale: 1, panX: 0, panY: 0 });
            return;
        }

        if (!image || !loupeEl) return;
        handledZoomRequestId = request.id;
        if (request.mode === 'zoom-in') {
            applyLoupeZoomStep(1);
            return;
        }
        if (request.mode === 'zoom-out') {
            applyLoupeZoomStep(-1);
            return;
        }
        if (request.mode === 'natural-scale') {
            applyLoupeNaturalScale(request.scale ?? 1, request.scale === 1);
            return;
        }

        const viewport = currentLoupeViewport();
        const imageSize = displaySize;
        const scale = computeLoupeActualSizeScale(viewport, imageSize);
        loupeViewSize = { mode: 'natural', scale: 1 };
        applyLoupeTransform(clampLoupePan(
            { scale, panX: 0, panY: 0 },
            viewport,
            imageSize,
        ));
    });

    function moveLoupeFocus(delta: number) {
        const total = $images.length;
        if (total === 0) return;
        focusedIndex.update(i => Math.max(0, Math.min(total - 1, i + delta)));
    }

    function scheduleWheelSwipeReset() {
        if (wheelSwipeResetTimer) clearTimeout(wheelSwipeResetTimer);
        wheelSwipeResetTimer = setTimeout(resetWheelSwipe, 180);
    }

    function resetWheelSwipe() {
        wheelSwipeX = 0;
        wheelSwipeY = 0;
        if (wheelSwipeResetTimer) {
            clearTimeout(wheelSwipeResetTimer);
            wheelSwipeResetTimer = null;
        }
    }

    function handleMouseDown(e: MouseEvent) {
        if ($loupeScale <= 1 || e.button !== 0 || e.ctrlKey) return;
        dragging = true;
        dragStartX = e.clientX;
        dragStartY = e.clientY;
        panStartX = $loupePanX;
        panStartY = $loupePanY;
    }

    function handleMouseMove(e: MouseEvent) {
        if (!dragging) return;
        if (!image || !loupeEl) {
            loupePanX.set(panStartX + (e.clientX - dragStartX));
            loupePanY.set(panStartY + (e.clientY - dragStartY));
            return;
        }
        const rect = loupeEl.getBoundingClientRect();
        const next = clampLoupePan(
            {
                scale: $loupeScale,
                panX: panStartX + (e.clientX - dragStartX),
                panY: panStartY + (e.clientY - dragStartY),
            },
            { width: rect.width, height: rect.height },
            displaySize,
        );
        applyLoupeTransform(next);
    }

    function handleMouseUp() {
        dragging = false;
    }

    function handleDblClick() {
        navigateBack();
    }

    // Crop mode
    let cropMode = $state(false);
    let cropStart = $state<CropPoint | null>(null);
    let cropEnd = $state<CropPoint | null>(null);
    let cropDrag = $state<CropDragState | null>(null);
    let cropSpaceHeld = $state(false);
    let cropping = $state(false);
    let currentCropRect = $derived(getCropRect());
    let cropSizeLabel = $derived(currentCropRect ? `${currentCropRect.width} x ${currentCropRect.height} px` : '');
    let canApplyCrop = $derived(
        !!currentCropRect && currentCropRect.width >= MIN_CROP_SIZE && currentCropRect.height >= MIN_CROP_SIZE
    );

    function enterCropMode() {
        if (isRaw) return;
        cropMode = true;
        cropStart = null;
        cropEnd = null;
    }

    function cancelCrop() {
        cropMode = false;
        cropStart = null;
        cropEnd = null;
        cropDrag = null;
        cropSpaceHeld = false;
    }

    function getCropRect() {
        if (!cropStart || !cropEnd || !image) return null;
        return cropRectFromImagePoints(cropStart, cropEnd, image.image.width, image.image.height);
    }

    function getCropSelectionPercent() {
        if (!cropStart || !cropEnd || !image) return null;
        return cropSelectionPercentFromImagePoints(cropStart, cropEnd, image.image.width, image.image.height);
    }

    function getCropPoint(e: MouseEvent): CropPoint | null {
        if (!imgEl || !image) return null;
        return clientToImagePoint(
            e.clientX,
            e.clientY,
            imgEl.getBoundingClientRect(),
            image.image.width,
            image.image.height
        );
    }

    function setCropRect(rect: CropRect) {
        cropStart = { x: rect.x, y: rect.y };
        cropEnd = { x: rect.x + rect.width, y: rect.y + rect.height };
    }

    async function applyCrop() {
        const rect = currentCropRect;
        if (!rect || !image || rect.width < MIN_CROP_SIZE || rect.height < MIN_CROP_SIZE) return;
        cropping = true;
        try {
            const outputPath = await cropImage(image.image.id, rect.x, rect.y, rect.width, rect.height);
            const focused = await focusImagePath(outputPath);
            showToast(focused ? 'Cropped copy created' : 'Cropped copy saved', { type: 'info', duration: 2000 });
        } catch (e) {
            showToast(`Crop failed: ${e}`, { type: 'error', duration: 5000 });
        }
        cropping = false;
        cancelCrop();
    }

    function handleCropMouseDown(e: MouseEvent) {
        if (e.button !== 0 || e.ctrlKey) return;
        if (!cropMode) return;
        e.preventDefault();
        e.stopPropagation();
        const point = getCropPoint(e);
        if (!point) return;
        const rect = currentCropRect;
        if (cropSpaceHeld && rect) {
            cropDrag = { type: 'move', startPointer: point, startRect: rect };
            return;
        }
        cropDrag = { type: 'draw', anchor: point };
        cropStart = point;
        cropEnd = point;
    }

    function handleCropMouseMove(e: MouseEvent) {
        if (!cropMode || !cropDrag || !image) return;
        e.preventDefault();
        e.stopPropagation();
        const point = getCropPoint(e);
        if (!point) return;
        if (cropDrag.type === 'draw') {
            cropStart = cropDrag.anchor;
            cropEnd = point;
            return;
        }
        if (cropDrag.type === 'move') {
            setCropRect(moveCropRect(
                cropDrag.startRect,
                point.x - cropDrag.startPointer.x,
                point.y - cropDrag.startPointer.y,
                image.image.width,
                image.image.height
            ));
            return;
        }
        setCropRect(resizeCropRectFromHandle(
            cropDrag.startRect,
            cropDrag.handle,
            point,
            image.image.width,
            image.image.height,
            MIN_CROP_SIZE
        ));
    }

    function handleCropMouseUp(e: MouseEvent) {
        e.preventDefault();
        e.stopPropagation();
        cropDrag = null;
        // Selection complete — user clicks Apply or Cancel
    }

    function handleCropSelectionMouseDown(e: MouseEvent) {
        if (e.button !== 0 || e.ctrlKey) return;
        if (!cropMode || !currentCropRect) return;
        e.preventDefault();
        e.stopPropagation();
        const point = getCropPoint(e);
        if (!point) return;
        cropDrag = { type: 'move', startPointer: point, startRect: currentCropRect };
    }

    function handleCropHandleMouseDown(e: MouseEvent, handle: CropResizeHandle) {
        if (e.button !== 0 || e.ctrlKey) return;
        if (!cropMode || !currentCropRect) return;
        e.preventDefault();
        e.stopPropagation();
        cropDrag = { type: 'resize', handle, startRect: currentCropRect };
    }

    $effect(() => {
        if (!cropMode) return;
        function handleCropKeyDown(e: KeyboardEvent) {
            if (e.key === 'Escape') {
                if (ctxMenu.visible) return;
                e.preventDefault();
                e.stopPropagation();
                cancelCrop();
                return;
            }
            if (e.code === 'Space') {
                cropSpaceHeld = true;
                if (currentCropRect) {
                    e.preventDefault();
                    e.stopPropagation();
                }
                return;
            }
            if (e.key === 'Enter' || e.key === 'Return' || (e.metaKey && e.key.toLowerCase() === 'k')) {
                e.preventDefault();
                e.stopPropagation();
                void applyCrop();
            }
        }
        function handleCropKeyUp(e: KeyboardEvent) {
            if (e.code === 'Space') {
                cropSpaceHeld = false;
            }
        }
        window.addEventListener('keydown', handleCropKeyDown, true);
        window.addEventListener('keyup', handleCropKeyUp, true);
        return () => {
            window.removeEventListener('keydown', handleCropKeyDown, true);
            window.removeEventListener('keyup', handleCropKeyUp, true);
        };
    });

    let isSelected = $derived(image ? $selectedIds.has(image.image.id) : false);
    let isShortlisted = $derived(image ? $shortlistIds.has(image.image.id) : false);

    async function copyPrompt() {
        if (!prompt) return;
        await navigator.clipboard.writeText(prompt);
        showToast('Prompt copied', { type: 'info', duration: 1500 });
    }

    let ctxMenu = $state<{ visible: boolean; x: number; y: number; imageId?: string }>({ visible: false, x: 0, y: 0 });

    // Never let an open action follow a different image through a swipe or refresh.
    $effect(() => {
        if (ctxMenu.visible && ctxMenu.imageId !== image?.image.id) ctxMenu.visible = false;
    });

    function handleContextMenu(e: MouseEvent) {
        if (e.defaultPrevented || allowsNativeTextMenu(e.target) || insideOpenMenu(e.target)) return;
        e.preventDefault();
        if (cropMode || !image) return;
        loupeEl?.focus({ preventScroll: true });
        ctxMenu = { visible: true, x: e.clientX, y: e.clientY, imageId: image.image.id };
    }
</script>
{#if developing && image}
    {#key image.image.id}
        <Develop id={image.image.id} hash={image.image.sha256_hash} {filename} raf={isRaf} initial={handoff?.id===image.image.id?handoff.element:undefined} close={closeDevelop}/>
    {/key}
{/if}

<!-- svelte-ignore a11y_no_static_element_interactions -->
<svelte:window onkeydown={handleSpaceDown} onkeyup={handleSpaceUp} />
<div class="loupe-wrapper" class:has-inspector={$showDetectionInspector}>
<!-- svelte-ignore a11y_no_static_element_interactions, a11y_no_noninteractive_element_interactions, a11y_click_events_have_key_events -->
<div
    class="loupe-container"
    bind:this={loupeEl}
    tabindex="-1"
    onwheel={handleWheel}
    onclick={(e) => { if (e.ctrlKey && e.button === 0) handleContextMenu(e); }}
    onmousedown={handleMouseDown}
    onmousemove={handleMouseMove}
    onmouseup={handleMouseUp}
    onmouseleave={handleMouseUp}
    ondblclick={handleDblClick}
    oncontextmenu={handleContextMenu}
    class:dragging
    class:zoomed={$loupeScale > 1}
>
    {#if image}
        <div
            class="image-frame"
            bind:this={imageFrameEl}
            data-agent-image-id={image.image.id}
            data-agent-filename={filename}
            data-agent-path={image.path}
            data-agent-thumbnail-path={image.thumbnail_path ?? ''}
            data-agent-rating={rating || ''}
            data-agent-decision={decision}
            data-agent-selected={isSelected}
            data-shortlisted={isShortlisted}
            data-agent-focused="true"
            data-agent-view-role="loupe-image"
        >
            {#if src}
                <img
                    bind:this={imgEl}
                    {src}
                    alt={filename}
                    draggable="false"
                    onerror={handleImageError}
                    class:blurred={shouldBlur}
                    class:unblurring={detectionsLoaded}
                    class:pixel-zoom={!isPdf && $loupeScale > 4}
                    style={holdingPdf ? heldStyle : imageTransformStyle}
                />
            {:else if !isPdf || pdfError || (!pdfLookupPending && !pdfPage)}
                <div class="preview-unavailable">{pdfError && isPdf ? pdfError : 'Preview unavailable'}</div>
            {/if}

            {#if shouldBlur}
                <div class="nsfw-overlay">
                    <div class="nsfw-label">NSFW BLURRED</div>
                    <div class="nsfw-hint">hold Space to peek</div>
                </div>
            {/if}

            {#if $showDetectionBoxes && imgEl}
                <div
                    class="bbox-layer"
                    style="
                        left: {imgEl.offsetLeft}px;
                        top: {imgEl.offsetTop}px;
                        width: {imgEl.offsetWidth}px;
                        height: {imgEl.offsetHeight}px;
                        {overlayTransformStyle}
                    "
                >
                    {#each [...detections, ...nsfwDetections] as det}
                        <div
                            class="bbox"
                            class:bbox-nsfw={det.class_name.includes('EXPOSED')}
                            style="
                                left: {det.x * 100}%;
                                top: {det.y * 100}%;
                                width: {det.width * 100}%;
                                height: {det.height * 100}%;
                            "
                        >
                            <span class="bbox-label">{det.class_name} {det.confidence.toFixed(2)}</span>
                        </div>
                    {/each}
                </div>
            {/if}
        </div>
    {/if}

    {#if cropMode}
        <!-- svelte-ignore a11y_no_static_element_interactions, a11y_no_noninteractive_element_interactions -->
        <div
            class="crop-overlay"
            class:space-move={cropSpaceHeld && currentCropRect}
            onmousedown={handleCropMouseDown}
            onmousemove={handleCropMouseMove}
            onmouseup={handleCropMouseUp}
            onmouseleave={handleCropMouseUp}
        >
            {#if cropStart && cropEnd && imgEl && image}
                {@const cropSelection = getCropSelectionPercent()}
                {#if cropSelection}
                    <div
                        class="crop-selection-layer"
                        style="
                            left: {imgEl.offsetLeft}px;
                            top: {imgEl.offsetTop}px;
                            width: {imgEl.offsetWidth}px;
                            height: {imgEl.offsetHeight}px;
                            {overlayTransformStyle}
                        "
                    >
                        <!-- svelte-ignore a11y_no_static_element_interactions, a11y_no_noninteractive_element_interactions -->
                        <div
                            class="crop-selection"
                            onmousedown={handleCropSelectionMouseDown}
                            style="
                                left: {cropSelection.left}%;
                                top: {cropSelection.top}%;
                                width: {cropSelection.width}%;
                                height: {cropSelection.height}%;
                            "
                        >
                            {#each CROP_HANDLES as handle}
                                <button
                                    type="button"
                                    class="crop-handle crop-handle-{handle}"
                                    aria-label="Resize crop {handle}"
                                    title="Resize crop"
                                    onmousedown={(e) => handleCropHandleMouseDown(e, handle)}
                                ></button>
                            {/each}
                        </div>
                    </div>
                {/if}
            {/if}
            <!-- svelte-ignore a11y_no_static_element_interactions -->
            <div
                class="crop-toolbar"
                onmousedown={(e) => e.stopPropagation()}
                onmouseup={(e) => e.stopPropagation()}
            >
                {#if cropSizeLabel}
                    <span class="crop-dimensions">{cropSizeLabel}</span>
                {/if}
                <button onclick={applyCrop} disabled={cropping || !canApplyCrop} title="Crop selection">
                    {cropping ? 'Cropping…' : '✓ Crop'}
                </button>
                <button onclick={cancelCrop} title="Cancel crop">✕ Cancel</button>
            </div>
        </div>
    {/if}

    {#if !hideOverlays && decision !== 'undecided'}
        <div class="mini-status" class:mini-accept={decision === 'accept'} class:mini-reject={decision === 'reject'}>
            {#if decision === 'accept'}✓{:else}×{/if}
        </div>
    {/if}

    {#if !hideOverlays && isSelected}
        <div class="mini-selected">SEL</div>
    {/if}

    {#if !hideOverlays && isShortlisted}
        <!-- Bookmark marker with labelled state: shape + title, not colour alone. -->
        <div class="mini-shortlisted" title="Shortlisted">
            <svg viewBox="0 0 24 24" fill="currentColor" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <path d="M6 3h12v18l-6-4.5L6 21z" />
            </svg>
            <span>Shortlisted</span>
        </div>
    {/if}

    {#if !hideOverlays && $showLoupeHistogram && histogram}
        <div class="loupe-histogram" aria-label="Histogram: luma and RGB tonal distribution">
            <div class="histogram-heading">
                <span class="histogram-title">Histogram</span>
                <span class="histogram-subtitle">Luma + RGB tonal distribution</span>
            </div>
            <svg class="loupe-histogram-svg" viewBox="0 0 255 48" preserveAspectRatio="none">
                <polyline class="histogram-line luma" points={histogramLumaPoints} />
                <polyline class="histogram-line red" points={histogramRedPoints} />
                <polyline class="histogram-line green" points={histogramGreenPoints} />
                <polyline class="histogram-line blue" points={histogramBluePoints} />
            </svg>
            <div class="histogram-flags">
                <span class="histogram-source">{histogramSourceLabel}</span>
                {#if histogramWarnings.clippedShadows}
                    <span class="histogram-warning">Clipped shadows</span>
                {/if}
                {#if histogramWarnings.clippedHighlights}
                    <span class="histogram-warning">Clipped highlights</span>
                {/if}
            </div>
        </div>
    {/if}

    {#if toastDecision}
        {#key toastKey}
        <div class="status-toast" class:toast-accept={toastDecision === 'accept'} class:toast-reject={toastDecision === 'reject'}>
            <span class="toast-icon">{toastDecision === 'accept' ? '✓' : '×'}</span>
            <span>{toastDecision === 'accept' ? 'Accepted' : 'Rejected'}</span>
        </div>
        {/key}
    {/if}

    {#if !hideOverlays}
    <div class="overlay-bar" class:pdf-bar={isPdf}>
        {#if image && !cropMode && (isRaf || /^jpe?g$/i.test(format))}
            <button class="develop-button" onmousedown={e=>e.stopPropagation()} onclick={openDevelop}>Develop</button>
        {/if}
        {#if image}
        <span class="filename">{filename}</span>
        <span class="sep">|</span>
        <span class="dim">{infoDimensions}</span>
        {#if showFormat}
            <span class="sep">|</span>
            <span class="fmt">{format}</span>
        {/if}
        {#if isRaf}
            <span class="sep">|</span>
            <span class="source" role="status" title={activeRafError ?? undefined}>
                {activeRaf ? 'RAW sensor' : activeRafError ? (src ? 'Embedded preview · RAW unavailable' : 'RAW unavailable') : 'Rendering RAW…'}
            </span>
        {/if}
        {#if sourceDisplay}
            <span class="sep">|</span>
            <span class="source">{sourceDisplay}</span>
        {/if}
        {#if pdfCurrentPageLabel}
            <span class="sep">|</span>
            <span class="pdf-page-controls">
                <button
                    class="pdf-page-button"
                    onmousedown={(e) => e.stopPropagation()}
                    onclick={() => setPdfPage(-1)}
                    disabled={pdfPageIndex <= 0}
                    title="Previous page" aria-keyshortcuts="ArrowUp PageUp"
                >‹</button>
                <span class="pdf-page-label" aria-live="polite">{pdfCurrentPageLabel}</span>
                <button
                    class="pdf-page-button"
                    onmousedown={(e) => e.stopPropagation()}
                    onclick={() => setPdfPage(1)}
                    disabled={!hasPdfPages() || pdfPageIndex + 1 >= pdfPageCount}
                    title="Next page" aria-keyshortcuts="ArrowDown PageDown"
                >›</button>
            </span>
        {/if}
        {#if rating > 0}
            <span class="sep">|</span>
            <span class="rating">
                {#each Array(rating) as _}
                    <span class="star">&#9733;</span>
                {/each}
            </span>
        {/if}
        {#if decision !== 'undecided'}
            <span class="sep">|</span>
            <span class="decision" class:accept={decision === 'accept'} class:reject={decision === 'reject'}>
                {decision}
            </span>
        {/if}
        {#if isShortlisted}
            <span class="sep">|</span>
            <span class="shortlist-flag">Shortlisted</span>
        {/if}
        {:else}
            <span class="empty-status">No image selected</span>
        {/if}
        <span class="sep">|</span>
        <button
            class="zoom"
            type="button"
            aria-haspopup="menu"
            aria-expanded={zoomMenu.visible}
            title="Zoom"
            onmousedown={(e) => e.stopPropagation()}
            onclick={openZoomMenu}
        >{zoomLabel}</button>
        {#if prompt}
            <span class="sep">|</span>
            <button class="prompt-toggle" onclick={() => promptExpanded = !promptExpanded}
                    title={promptExpanded ? 'Collapse prompt' : 'Show full prompt'}>
                ✦ {promptExpanded ? 'Hide prompt' : 'Prompt'}
            </button>
        {/if}
    </div>
    {#if zoomMenu.visible}
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
            class="zoom-menu"
            style="left: {zoomMenu.x}px; top: {zoomMenu.y}px;"
            role="menu"
            tabindex="-1"
            bind:this={zoomMenuEl}
            onmousedown={(e) => e.stopPropagation()}
            onclick={(e) => e.stopPropagation()}
            onkeydown={(e) => e.stopPropagation()}
        >
            <button
                class="zoom-menu-item"
                class:active={loupeViewSize.mode === 'fit'}
                onclick={selectFitIn}
                role="menuitem"
            >Fit In <span class="zoom-menu-value">{Math.round(naturalZoomScale / $loupeScale * 100)}%</span></button>
            <button
                class="zoom-menu-item"
                class:active={loupeViewSize.mode === 'natural' && Math.abs(naturalZoomScale - 1) < 0.01}
                onclick={() => selectZoomPreset(1)}
                role="menuitem"
            >
                <span>Actual Size</span>
                <span class="zoom-menu-value">100%</span>
            </button>
            <div class="zoom-menu-separator"></div>
            {#each LOUPE_NATURAL_ZOOM_PRESETS as preset}
                {#if preset !== 1}
                    <button
                        class="zoom-menu-item"
                        class:active={loupeViewSize.mode === 'natural' && Math.abs(naturalZoomScale - preset) < 0.01}
                        onclick={() => selectZoomPreset(preset)}
                        role="menuitem"
                    >{Math.round(preset * 100)}%</button>
                {/if}
            {/each}
        </div>
    {/if}
    {#if prompt && promptExpanded}
        <div class="prompt-panel">
            <div class="prompt-header">
                <span class="prompt-label">PROMPT</span>
                <button class="prompt-copy" onclick={copyPrompt} title="Copy prompt">
                    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" width="13" height="13">
                        <rect x="9" y="9" width="13" height="13" rx="2" ry="2"/>
                        <path d="M5 15H4a2 2 0 01-2-2V4a2 2 0 012-2h9a2 2 0 012 2v1"/>
                    </svg>
                    Copy
                </button>
                <button class="prompt-action" onclick={() => resubmitVisible = true} title="Re-generate with this prompt">
                    Re-generate
                </button>
            </div>
            <div class="prompt-text" data-native-text-menu>{prompt}</div>
            {#if genModel || genProvider || genSeed}
                <div class="prompt-meta">
                    {#if genProvider}<span class="meta-tag">{genProvider}</span>{/if}
                    {#if genModel}<span class="meta-tag">{genModel}</span>{/if}
                    {#if genSeed}<span class="meta-tag">seed:{genSeed}</span>{/if}
                </div>
            {/if}
        </div>
    {/if}
    {/if}

    {#if ctxMenu.visible && image && ctxMenu.imageId === image.image.id}
        {#key ctxMenu}
            <ContextMenu
                {image}
                x={ctxMenu.x}
                y={ctxMenu.y}
                onclose={() => ctxMenu.visible = false}
            />
        {/key}
    {/if}
</div>

    <PromptResubmitDialog
        visible={resubmitVisible}
        initialPrompt={prompt ?? ''}
        sourceImageId={image?.image.id ?? null}
        onclose={() => resubmitVisible = false}
        ongenerated={(ids, jobId) => {}}
    />

{#if $showDetectionInspector}
    <div class="inspector">
        <div class="inspector-header">DETECTIONS</div>
        {#if detections.length > 0}
            <div class="inspector-section">OBJECTS</div>
            {#each detections as det}
                <div class="inspector-row">
                    <span class="inspector-class">{det.class_name}</span>
                    <span class="inspector-conf">{det.confidence.toFixed(2)}</span>
                </div>
            {/each}
        {:else}
            <div class="inspector-empty">no objects</div>
        {/if}

        <div class="inspector-section">NSFW</div>
        {#if nsfwDetections.length > 0}
            {#each nsfwDetections as det}
                <div class="inspector-row">
                    <span class="inspector-class nsfw">{det.class_name}</span>
                    <span class="inspector-conf">{det.confidence.toFixed(2)}</span>
                </div>
            {/each}
        {:else}
            <div class="inspector-empty">none</div>
        {/if}

        {#if visionMeta.length > 0}
            <div class="inspector-section">VISION</div>
            {#each visionMeta as [key, value, _source]}
                <div class="inspector-meta-row">
                    <span class="meta-key">{key}</span>
                    <span class="meta-value">{value}</span>
                </div>
            {/each}
        {/if}
    </div>
{/if}
</div>

<style>
    .loupe-wrapper {
        grid-area: main;
        display: flex;
        overflow: hidden;
    }
    .loupe-wrapper.has-inspector .loupe-container {
        flex: 1;
    }
    .loupe-container {
        flex: 1;
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        background: var(--bg);
        overflow: hidden;
        position: relative;
        cursor: default;
    }
    .loupe-container.zoomed {
        cursor: grab;
    }
    .loupe-container.dragging {
        cursor: grabbing;
    }
    .image-frame {
        position: relative;
        display: flex;
        align-items: center;
        justify-content: center;
        width: 100%;
        flex: 1 1 auto;
        min-height: 0;
    }
    img {
        max-width: 100%;
        max-height: 100%;
        object-fit: contain;
        transform-origin: center center;
        user-select: none;
        -webkit-user-drag: none;
    }
    img.blurred {
        filter: blur(30px) brightness(0.5);
    }
    img.unblurring {
        transition: filter 0.2s;
    }
    img.pixel-zoom {
        image-rendering: pixelated;
    }
    .preview-unavailable {
        color: var(--text-secondary);
        font-size: 14px;
        text-align: center;
    }
    .empty-status {
        color: var(--text-secondary);
    }
    .develop-button { background:#283b40;color:#cde6ec;border:1px solid #50686d;border-radius:5px;padding:3px 9px;cursor:pointer; }
    .overlay-bar {
        position: relative;
        flex: 0 0 auto;
        width: 100%;
        box-sizing: border-box;
        display: flex;
        align-items: center;
        gap: 8px;
        min-height: 32px;
        margin-top: auto;
        padding: 0 12px;
        background: var(--bg);
        font-size: 11px;
        overflow: hidden;
        white-space: nowrap;
        z-index: 2;
    }
    .filename {
        color: var(--text);
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
    }
    .sep {
        color: var(--border);
    }
    .dim, .fmt {
        color: var(--text-secondary);
    }
    .pdf-bar {
        container-type: inline-size;
        min-height: 36px;
    }
    .pdf-bar .dim, .pdf-bar .fmt {
        color: var(--text-caption);
    }
    .pdf-bar .zoom {
        font-size: 12px;
        min-width: 46px;
        min-height: 26px;
    }
    @container (max-width: 460px) {
        .pdf-bar .dim, .pdf-bar .fmt, .pdf-bar .sep {
            display: none;
        }
    }
    .pdf-page-controls {
        flex-shrink: 0;
        margin-left: auto;
        display: inline-flex;
        align-items: center;
        gap: 6px;
    }
    .pdf-page-button {
        border: 1px solid var(--border);
        color: var(--text);
        background: rgba(255, 255, 255, 0.08);
        border-radius: 4px;
        width: 26px;
        height: 26px;
        padding: 0;
        line-height: 16px;
        cursor: pointer;
        font-size: 16px;
        font-family: var(--font);
    }
    .pdf-page-button:hover:enabled, .pdf-page-button:focus-visible {
        border-color: var(--blue);
    }
    .pdf-page-button:disabled {
        opacity: 0.45;
        cursor: not-allowed;
    }
    .pdf-page-label {
        color: var(--blue);
        min-width: 68px;
        text-align: center;
        font-size: 12px;
    }
    .source {
        color: var(--purple);
    }
    .rating {
        display: flex;
        gap: 1px;
    }
    .star {
        color: var(--orange);
        font-size: 12px;
    }
    .decision {
        text-transform: uppercase;
        font-size: 10px;
        color: var(--text-secondary);
    }
    .decision.accept {
        color: var(--green);
    }
    .decision.reject {
        color: var(--red);
    }
    .shortlist-flag {
        font-size: 10px;
        font-weight: 600;
        color: var(--purple);
    }
    .zoom {
        border: none;
        background: transparent;
        color: var(--blue);
        cursor: pointer;
        font: inherit;
        padding: 0;
    }
    .zoom:hover,
    .zoom:focus {
        color: var(--text);
        outline: none;
    }
    .zoom-menu {
        position: fixed;
        z-index: var(--z-context-menu);
        min-width: 168px;
        max-height: calc(100vh - 24px);
        overflow-y: auto;
        padding: 4px 0;
        border: 1px solid var(--border);
        border-radius: var(--radius);
        background: var(--surface);
        box-shadow: 0 4px 12px var(--bg);
        font-family: var(--font);
        font-size: 12px;
    }
    .zoom-menu-item {
        display: flex;
        align-items: center;
        justify-content: space-between;
        width: 100%;
        min-height: 28px;
        box-sizing: border-box;
        border: none;
        background: transparent;
        color: var(--text);
        cursor: pointer;
        font: inherit;
        padding: 5px 12px;
        text-align: left;
        white-space: nowrap;
    }
    .zoom-menu-item:hover,
    .zoom-menu-item:focus {
        background: var(--blue);
        color: var(--bg);
        outline: none;
    }
    .zoom-menu-item.active {
        color: var(--blue);
    }
    .zoom-menu-item.active:hover,
    .zoom-menu-item.active:focus {
        color: var(--bg);
    }
    .zoom-menu-value {
        color: var(--text-secondary);
    }
    .zoom-menu-item:hover .zoom-menu-value,
    .zoom-menu-item:focus .zoom-menu-value {
        color: var(--bg);
    }
    .zoom-menu-separator {
        height: 1px;
        margin: 4px 0;
        background: var(--border);
    }
    .prompt-toggle {
        background: none;
        border: none;
        color: rgba(255,255,255,0.7);
        cursor: pointer;
        font-size: 0.75rem;
        padding: 0;
        font-family: inherit;
    }
    .prompt-toggle:hover {
        color: #fff;
    }
    .prompt-panel {
        position: absolute;
        bottom: 36px;
        left: 0;
        right: 0;
        background: rgba(0,0,0,0.9);
        padding: 12px 16px;
        font-size: 13px;
        color: rgba(255,255,255,0.92);
        line-height: 1.6;
        max-height: 240px;
        overflow-y: auto;
        backdrop-filter: blur(12px);
        z-index: 10;
        border-top: 1px solid rgba(255,255,255,0.08);
    }
    .prompt-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        margin-bottom: 8px;
    }
    .prompt-label {
        font-size: 9px;
        font-weight: 700;
        letter-spacing: 0.1em;
        color: rgba(255,255,255,0.4);
    }
    .prompt-copy {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        background: rgba(255,255,255,0.08);
        border: 1px solid rgba(255,255,255,0.15);
        border-radius: 4px;
        color: rgba(255,255,255,0.7);
        padding: 3px 8px;
        font-size: 10px;
        font-family: inherit;
        cursor: pointer;
        transition: background 0.15s, color 0.15s;
    }
    .prompt-copy:hover {
        background: rgba(255,255,255,0.15);
        color: #fff;
    }
    .prompt-text {
        white-space: pre-wrap;
        word-break: break-word;
        user-select: text;
    }
    .mini-selected {
        position: absolute;
        top: 18px;
        left: 18px;
        z-index: 20;
        display: grid;
        place-items: center;
        padding: 3px 8px;
        border-radius: 4px;
        font-size: 10px;
        font-weight: 700;
        letter-spacing: 0.06em;
        pointer-events: none;
        background: var(--blue);
        color: var(--bg);
        box-shadow: 0 0 0 1px rgba(8, 8, 12, 0.8), 0 8px 22px rgba(0, 0, 0, 0.34);
    }
    .mini-shortlisted {
        position: absolute;
        top: 18px;
        left: 64px;
        z-index: 20;
        display: flex;
        align-items: center;
        gap: 5px;
        padding: 3px 8px;
        border-radius: 4px;
        font-size: 10px;
        font-weight: 700;
        letter-spacing: 0.06em;
        pointer-events: none;
        background: var(--purple);
        color: var(--bg);
        box-shadow: 0 0 0 1px rgba(8, 8, 12, 0.8), 0 8px 22px rgba(0, 0, 0, 0.34);
    }
    .mini-shortlisted svg {
        width: 11px;
        height: 11px;
    }
    /* Decision badge (persistent) */
    .mini-status {
        position: absolute;
        top: 18px;
        right: 18px;
        z-index: 20;
        display: grid;
        place-items: center;
        width: 32px;
        height: 28px;
        border: 1px solid var(--border);
        border-radius: var(--radius);
        background: var(--surface);
        color: var(--text-secondary);
        font-size: 16px;
        font-weight: 700;
        line-height: 1;
        pointer-events: none;
        box-shadow: 0 0 0 1px var(--bg);
        opacity: 0.96;
    }
    .mini-status.mini-accept {
        border-color: var(--green);
        color: var(--green);
    }
    .mini-status.mini-reject {
        border-color: var(--red);
        color: var(--red);
    }
    .loupe-histogram {
        position: absolute;
        top: 56px;
        right: 18px;
        z-index: 18;
        width: min(280px, calc(100vw - 36px));
        padding: 8px;
        border: 1px solid var(--border);
        border-radius: var(--radius);
        background: color-mix(in srgb, var(--surface) 88%, transparent);
        backdrop-filter: blur(14px);
        pointer-events: none;
    }
    .histogram-heading {
        display: flex;
        flex-direction: column;
        gap: 2px;
        margin-bottom: 6px;
    }
    .histogram-title {
        color: var(--text);
        font-size: 11px;
        font-weight: 700;
        line-height: 1.2;
        text-transform: uppercase;
    }
    .histogram-subtitle {
        color: var(--text-secondary);
        font-size: 10px;
        line-height: 1.2;
    }
    .loupe-histogram-svg {
        display: block;
        width: 100%;
        height: 54px;
        background: var(--bg);
        border: 1px solid var(--border);
    }
    .histogram-line {
        fill: none;
        stroke-width: 1.5;
        vector-effect: non-scaling-stroke;
    }
    .histogram-line.luma {
        stroke: var(--text-secondary);
    }
    .histogram-line.red {
        stroke: var(--red);
    }
    .histogram-line.green {
        stroke: var(--green);
    }
    .histogram-line.blue {
        stroke: var(--blue);
    }
    .histogram-flags {
        display: flex;
        flex-wrap: wrap;
        gap: 6px;
        margin-top: 6px;
        font-size: 10px;
        line-height: 1.3;
    }
    .histogram-source {
        color: var(--text-secondary);
    }
    .histogram-warning {
        color: var(--orange);
        text-transform: uppercase;
    }
    /* Decision toast (transient) */
    .status-toast {
        position: absolute;
        left: 50%;
        bottom: 56px;
        z-index: 30;
        transform: translateX(-50%);
        display: inline-flex;
        align-items: center;
        gap: 10px;
        height: 42px;
        padding: 0 16px;
        background: rgba(8, 8, 12, 0.76);
        border: 1px solid color-mix(in srgb, currentColor 32%, transparent);
        border-radius: 999px;
        backdrop-filter: blur(16px);
        -webkit-backdrop-filter: blur(16px);
        font-size: 13px;
        letter-spacing: 0.04em;
        text-transform: uppercase;
        box-shadow: 0 12px 32px rgba(0, 0, 0, 0.36);
        pointer-events: none;
        animation: status-pop 720ms ease-out forwards;
    }
    .toast-icon {
        display: grid;
        place-items: center;
        width: 24px;
        height: 24px;
        border-radius: 50%;
        font-size: 15px;
        font-weight: 700;
    }
    .toast-accept {
        color: var(--green);
    }
    .toast-accept .toast-icon {
        background: var(--green);
        color: var(--bg);
    }
    .toast-reject {
        color: var(--red);
    }
    .toast-reject .toast-icon {
        background: var(--red);
        color: var(--bg);
    }
    @keyframes status-pop {
        0% { opacity: 0; transform: translateX(-50%) translateY(8px) scale(0.96); }
        14% { opacity: 1; transform: translateX(-50%) translateY(0) scale(1); }
        78% { opacity: 1; transform: translateX(-50%) translateY(0) scale(1); }
        100% { opacity: 0; transform: translateX(-50%) translateY(-4px) scale(0.98); }
    }
    /* Bounding boxes */
    .bbox-layer {
        position: absolute;
        transform-origin: center center;
        pointer-events: none;
    }
    .bbox {
        position: absolute;
        border: 1px solid var(--green);
        pointer-events: none;
    }
    .bbox-nsfw {
        border-color: var(--red);
    }
    .bbox-label {
        position: absolute;
        top: -16px;
        left: 0;
        font-size: 9px;
        padding: 1px 4px;
        background: rgba(8, 8, 12, 0.8);
        color: var(--green);
        white-space: nowrap;
    }
    .bbox-nsfw .bbox-label {
        color: var(--red);
    }
    /* NSFW overlay */
    .nsfw-overlay {
        position: absolute;
        inset: 0;
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        pointer-events: none;
    }
    .nsfw-label {
        font-size: 14px;
        font-weight: 700;
        color: var(--red);
        letter-spacing: 0.1em;
    }
    .nsfw-hint {
        font-size: 10px;
        color: var(--text-secondary);
        margin-top: 4px;
    }
    /* Inspector panel */
    .inspector {
        width: 180px;
        background: var(--surface);
        border-left: 1px solid var(--border);
        padding: 8px;
        overflow-y: auto;
        font-size: 11px;
    }
    .inspector-header {
        font-size: 10px;
        font-weight: 700;
        color: var(--text-secondary);
        letter-spacing: 0.1em;
        margin-bottom: 8px;
    }
    .inspector-section {
        font-size: 9px;
        font-weight: 700;
        color: var(--text-secondary);
        letter-spacing: 0.08em;
        margin-top: 8px;
        margin-bottom: 4px;
    }
    .inspector-row {
        display: flex;
        justify-content: space-between;
        padding: 2px 0;
    }
    .inspector-class {
        color: var(--purple);
    }
    .inspector-class.nsfw {
        color: var(--red);
    }
    .inspector-conf {
        color: var(--text-secondary);
    }
    .inspector-empty {
        color: var(--text-secondary);
        font-style: italic;
        font-size: 10px;
    }
    .inspector-meta-row {
        display: flex;
        flex-direction: column;
        padding: 1px 0;
        font-size: 10px;
    }
    .meta-key {
        color: var(--text-secondary);
        font-size: 9px;
    }
    .meta-value {
        color: var(--text);
        word-break: break-word;
    }
    .prompt-meta {
        display: flex;
        gap: 6px;
        margin-top: 6px;
        flex-wrap: wrap;
    }
    .meta-tag {
        background: var(--surface);
        color: var(--text-secondary);
        padding: 1px 6px;
        border-radius: 3px;
        font-size: 10px;
        font-family: var(--font);
    }
    /* Crop mode */
    .crop-overlay {
        position: absolute;
        inset: 0;
        cursor: crosshair;
        z-index: 20;
    }
    .crop-overlay.space-move {
        cursor: move;
    }
    .crop-selection-layer {
        position: absolute;
        transform-origin: center center;
        overflow: hidden;
        pointer-events: none;
    }
    .crop-selection {
        position: absolute;
        border: 2px dashed var(--blue);
        background: color-mix(in srgb, var(--blue) 8%, transparent);
        box-shadow: 0 0 0 9999px color-mix(in srgb, var(--bg) 58%, transparent);
        cursor: move;
        pointer-events: auto;
    }
    .crop-handle {
        position: absolute;
        width: 10px;
        height: 10px;
        padding: 0;
        border: 2px solid var(--bg);
        border-radius: 50%;
        background: var(--blue);
        box-shadow: 0 0 0 1px var(--border);
    }
    .crop-handle-nw { top: -6px; left: -6px; cursor: nwse-resize; }
    .crop-handle-n { top: -6px; left: 50%; transform: translateX(-50%); cursor: ns-resize; }
    .crop-handle-ne { top: -6px; right: -6px; cursor: nesw-resize; }
    .crop-handle-e { top: 50%; right: -6px; transform: translateY(-50%); cursor: ew-resize; }
    .crop-handle-se { right: -6px; bottom: -6px; cursor: nwse-resize; }
    .crop-handle-s { bottom: -6px; left: 50%; transform: translateX(-50%); cursor: ns-resize; }
    .crop-handle-sw { bottom: -6px; left: -6px; cursor: nesw-resize; }
    .crop-handle-w { top: 50%; left: -6px; transform: translateY(-50%); cursor: ew-resize; }
    .crop-handle:focus-visible {
        outline: 2px solid var(--text);
        outline-offset: 2px;
    }
    .crop-toolbar {
        position: absolute;
        bottom: 48px;
        left: 50%;
        transform: translateX(-50%);
        background: color-mix(in srgb, var(--bg) 88%, transparent);
        padding: 8px 16px;
        border: 1px solid var(--border);
        border-radius: var(--radius);
        display: flex;
        gap: 12px;
        align-items: center;
        backdrop-filter: blur(8px);
        z-index: 1;
    }
    .crop-dimensions {
        color: var(--blue);
        font-size: 11px;
        white-space: nowrap;
    }
    .crop-toolbar button {
        background: none;
        border: 1px solid color-mix(in srgb, var(--text) 30%, transparent);
        color: var(--text);
        padding: 4px 12px;
        border-radius: var(--radius);
        cursor: pointer;
        font-size: 0.8rem;
    }
    .crop-toolbar button:hover:not(:disabled) {
        background: color-mix(in srgb, var(--text) 10%, transparent);
    }
    .crop-toolbar button:disabled {
        opacity: 0.4;
    }
    .prompt-action {
        background: var(--blue);
        color: var(--bg);
        border: none;
        border-radius: var(--radius);
        font-family: var(--font);
        font-size: 11px;
        padding: 2px 8px;
        cursor: pointer;
        margin-left: auto;
    }
    .prompt-action:hover {
        filter: brightness(1.15);
    }
</style>
