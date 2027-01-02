import { describe, expect, it } from 'vitest';
import { effectiveZoom, fitZoom, isPdfCancelled, keptZoom, openPdfDocument, pagesFound, pagesFrom, pdfErrorKind, PDF_TO_CSS_UNITS, renderPixelRatio, safePdfUrl, stepZoom, visiblePage, wordsOf, ZOOM_STEPS } from './pdf';
import { findPattern } from './windowFind';

/** Builds a minimal valid two-page PDF with selectable text, for parsing tests without fixtures. */
function minimalPdf(pages: string[]): Uint8Array {
  const objects: string[] = [];
  objects.push('1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n');
  const kids = pages.map((_, i) => `${3 + i * 2} 0 R`).join(' ');
  objects.push(`2 0 obj\n<< /Type /Pages /Kids [${kids}] /Count ${pages.length} >>\nendobj\n`);
  const fontObj = 3 + pages.length * 2;
  pages.forEach((text, i) => {
    const pageId = 3 + i * 2;
    const contentId = pageId + 1;
    const escaped = text.replace(/([()\\])/g, '\\$1');
    const stream = `BT /F1 18 Tf 72 720 Td (${escaped}) Tj ET`;
    objects.push(`${pageId} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 ${fontObj} 0 R >> >> /Contents ${contentId} 0 R >>\nendobj\n`);
    objects.push(`${contentId} 0 obj\n<< /Length ${stream.length} >>\nstream\n${stream}\nendstream\nendobj\n`);
  });
  objects.push(`${fontObj} 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n`);

  let body = '%PDF-1.4\n';
  const offsets: number[] = [];
  for (const obj of objects) {
    offsets.push(body.length);
    body += obj;
  }
  const xrefAt = body.length;
  body += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n`;
  for (const off of offsets) body += `${String(off).padStart(10, '0')} 00000 n \n`;
  body += `trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xrefAt}\n%%EOF\n`;
  return new TextEncoder().encode(body);
}

describe('PDF zoom and layout helpers', () => {
  it('fits a page to the stage width within comfortable bounds', () => {
    // US Letter (612pt = 816px at 100%) inside a 968px stage (920px after gutter).
    expect(fitZoom(612, 968)).toBeCloseTo(920 / (612 * PDF_TO_CSS_UNITS), 4);
    // Narrow receipt caps at 150% rather than blowing up to fill the dialog.
    expect(fitZoom(200, 1100)).toBe(1.5);
    // Huge architectural sheet stays readable down to the floor.
    expect(fitZoom(6000, 500)).toBe(0.25);
    expect(fitZoom(0, 800)).toBe(1);
    expect(effectiveZoom('fit', 612, 968)).toBeCloseTo(fitZoom(612, 968), 6);
    expect(effectiveZoom(1.25, 612, 968)).toBe(1.25);
  });

  it('steps through discrete zoom stops in either direction', () => {
    expect(stepZoom(1, 1)).toBe(1.25);
    expect(stepZoom(1, -1)).toBe(0.75);
    // From an intermediate fit zoom (e.g. 113%), stepping lands on the next clean stop.
    expect(stepZoom(1.13, 1)).toBe(1.25);
    expect(stepZoom(1.13, -1)).toBe(1);
    expect(stepZoom(ZOOM_STEPS[ZOOM_STEPS.length - 1], 1)).toBe(ZOOM_STEPS[ZOOM_STEPS.length - 1]);
    expect(stepZoom(ZOOM_STEPS[0], -1)).toBe(ZOOM_STEPS[0]);
  });

  it('keeps the wheel to what the buttons go to, and to a fitted size that’s smaller still', () => {
    expect([keptZoom(1.13, 1.2), keptZoom(9, 1.2), keptZoom(0.1, 1.2)]).toEqual([1.13, 3, 0.5]);
    expect([keptZoom(0.1, 0.3), keptZoom(0.31, 0.3)]).toEqual([0.3, 0.31]);
  });

  it('clamps canvas pixel ratios to keep memory bounded on high-zoom Retina pages', () => {
    expect(renderPixelRatio(816, 1056, 2)).toBe(2);
    expect(renderPixelRatio(816, 1056, 4)).toBe(3);
    expect(renderPixelRatio(816, 1056, 0.5)).toBe(1);
    // Very large zoomed page scales DPR down so total pixels stay under the 16M cap.
    const ratio = renderPixelRatio(3000, 4000, 2);
    expect(ratio).toBeLessThan(2);
    expect(3000 * ratio * 4000 * ratio).toBeLessThanOrEqual(16_000_001);
    // An oversized sheet whose CSS area itself exceeds 16M pixels (e.g. 24x36 in at 300%) scales
    // below 1 rather than clamping at 1 and blowing past the backing-store cap.
    const giant = renderPixelRatio(6912, 10368, 2);
    expect(giant).toBeLessThan(1);
    expect(Math.floor(6912 * giant) * Math.floor(10368 * giant)).toBeLessThanOrEqual(16_000_000);
  });

  it('tracks which page sits at the viewport target', () => {
    const pages = [
      { page: 1, top: -900, bottom: -50 },
      { page: 2, top: -34, bottom: 900 },
      { page: 3, top: 916, bottom: 1850 },
    ];
    expect(visiblePage(pages, 200)).toBe(2);
    // In the gap between page 1 and page 2, picks the closer one.
    expect(visiblePage(pages, -45)).toBe(1);
    expect(visiblePage(pages, -38)).toBe(2);
    // Short landscape pages scrolled to the bottom keep the final page current even when its top
    // sits below the 30% viewport probe.
    const slides = [
      { page: 1, top: -122, bottom: 283 },
      { page: 2, top: 299, bottom: 704 },
    ];
    expect(visiblePage(slides, 217, false)).toBe(1);
    expect(visiblePage(slides, 217, true)).toBe(2);
    expect(visiblePage([], 0)).toBe(1);
  });
});

describe('finding words in a PDF', () => {
  it('reads its pages from the one in view on, and round', () => {
    expect(pagesFrom(3, 5)).toEqual([3, 4, 5, 1, 2]);
    expect(pagesFrom(1, 2)).toEqual([1, 2]);
  });

  it('reads a page’s words with a break where a line of it ends, as its text layer has them', () => {
    const items = [{ str: 'Interior' }, { str: ' ' }, { str: 'Lighting', hasEOL: true }, { type: 'beginMarkedContent' }, { str: 'Schedule', hasEOL: false }];
    expect(wordsOf({ items })).toBe('Interior Lighting\nSchedule');
  });

  it('names the pages that say it, as far as they’ve been read, and no more than hold what a find marks', () => {
    const words = new Map([[1, 'A lamp.'], [2, 'Nothing here.'], [4, 'Two lamps, one LAMP.']]);
    expect(pagesFound(findPattern('lamp')!, words, 2, 5)).toEqual([4, 1]);
    const many = new Map(Array.from({ length: 9 }, (_, i) => [i + 1, 'lamp '.repeat(400)] as const));
    expect(pagesFound(findPattern('lamp')!, many, 1, 9)).toEqual([1, 2, 3]);
  });
});

describe('PDF link safety and errors', () => {
  it('allows only web URLs that open_url accepts from PDF annotations', () => {
    expect(safePdfUrl('https://codealong.com/docs')).toBe('https://codealong.com/docs');
    expect(safePdfUrl('http://example.com')).toBe('http://example.com/');
    expect(safePdfUrl('mailto:team@example.com')).toBeNull();
    expect(safePdfUrl('javascript:alert(1)')).toBeNull();
    expect(safePdfUrl('file:///etc/passwd')).toBeNull();
    expect(safePdfUrl('data:text/html,<script>alert(1)</script>')).toBeNull();
    expect(safePdfUrl('')).toBeNull();
    expect(safePdfUrl(null)).toBeNull();
  });

  it('classifies PDF.js exceptions cleanly', () => {
    expect(pdfErrorKind({ name: 'PasswordException' })).toBe('password');
    expect(pdfErrorKind({ name: 'InvalidPDFException' })).toBe('invalid');
    expect(pdfErrorKind(new Error('disk error'))).toBe('other');
    expect(isPdfCancelled({ name: 'RenderingCancelledException' })).toBe(true);
    expect(isPdfCancelled({ name: 'AbortException' })).toBe(true);
    expect(isPdfCancelled(new Error('nope'))).toBe(false);
  });
});

describe('PDF.js integration', () => {
  it('parses a real multi-page PDF and extracts its dimensions and text', async () => {
    const opened = await openPdfDocument(minimalPdf(['Third-Party Management Policy', 'Appendix A: Review Checklist']));
    try {
      expect(opened.doc.numPages).toBe(2);
      const p1 = await opened.doc.getPage(1);
      const vp = p1.getViewport({ scale: 1 });
      expect([vp.width, vp.height]).toEqual([612, 792]);
      expect(vp.convertToViewportPoint(72, 720)).toEqual([72, 72]);
      const text1 = await p1.getTextContent();
      expect(text1.items.map((it) => ('str' in it ? it.str : '')).join('')).toContain('Third-Party Management Policy');
      const p2 = await opened.doc.getPage(2);
      const text2 = await p2.getTextContent();
      expect(text2.items.map((it) => ('str' in it ? it.str : '')).join('')).toContain('Appendix A: Review Checklist');
    } finally {
      opened.destroy();
    }
  });

  it('rejects corrupt bytes as an invalid PDF', async () => {
    const bad = new TextEncoder().encode('<html>Not a PDF</html>');
    await expect(openPdfDocument(bad)).rejects.toSatisfy((err: unknown) => pdfErrorKind(err) === 'invalid');
  });
});
