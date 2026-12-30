# Eye review

Select two or more portraits in Grid, switch to Compare and choose **Rank eyes**. Without a multi-selection, the two visible frames are used. Select frames of the same subject at a similar distance and exposure.

The review reads local originals one at a time through Cull’s original-file resolver. Apple Vision on macOS finds the eye outlines when it detects one face. Other platforms, missed faces and groups require **Mark eyes**. Click both eyes of the same person, or move the cursor with the arrow keys and press Enter for each eye. Hold Shift to move faster. If an original is unavailable, reconnect its source and retry. For unsupported formats such as camera RAW, use a JPEG export.

## Reading the list

- The two crops show original detail at one source pixel per display pixel. Left and right follow the picture. Zoom and screen scaling outside Cull can affect display.
- The score uses the lower of the two eyes’ contrast-adjusted gradient strengths. Both eye areas are normalized to 96 × 64 samples and lightly smoothed for scoring. The display crops are separate. Scores are relative, not percentages. Noise, sharpening, makeup and glasses can change the order.
- A lid opening below 16% of the eye width on either side flags a possible blink. Squinting can also trigger it. Tiny detections and manual positions have unknown blink status. Confirm **Eyes open** or **Blink** to override, or **Reset** to restore the automatic result.
- Frames with measurable detail and no blink flag come first, sorted by score. Other frames remain available below them. A suggestion requires two comparable photos and a lead over 5% on displayed scores. These thresholds are heuristics. The review does not judge expression.

Use ↑ and ↓ to browse. **Accept** saves only the current frame using Cull’s normal decision command. Accept another to keep two. **Undo accept** restores the last accepted frame’s prior decision. Close to leave the review. The analysis and corrections are temporary. Originals stay unchanged. No model download, network service or identity matching is used.
