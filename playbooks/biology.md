# Molecular biology, blots, microscopy, omics

Usual problems: the same band, cell field or plot used for different experiments, spliced or erased blots,
copied values in supplementary spreadsheets.

1. **Get the figures as files.** Publisher downloads beat images cut from a PDF.
   `sic scan figures/ paper.pdf --only image` compares every figure with every other, including rotated, mirrored and rescaled copies.
2. **Look at every image finding yourself.** Crop both boxes from `at`, put them side by side, undo the rotation or flip that is reported.
   Same specks of dirt and same noise mean one source image. Same general shape does not.
   Then read both legends: a reused loading control that is declared is fine; the same panel under two different treatments is not.
3. **Compare with the authors' earlier papers**, where most reuse across papers is found: `sic compare fig_2019.png fig_2021.png`
4. **What the image checks miss.** Heavy blur, very small panels, low-contrast blots, and generated images with metadata removed. View the figures as well.
   For AI-generated drawings, look for labels that are not words and anatomy that does not exist.
5. **Spreadsheets.** `sic scan supplement/ --only data`. qPCR Ct values, densitometry and animal weights should not share decimals or runs of values.
   `data.gene_dates` flags gene names turned into dates (an accident, but a sign that nobody checked).
6. **Numbers in the text.** Percentages of cells or animals with small n: `stats.percent`. n per group against the points visible in the plot.
7. **Sequences and reagents.** Look up a few primers, cell lines (RRID) and antibodies. A primer that targets another gene is a known paper-mill trace.
