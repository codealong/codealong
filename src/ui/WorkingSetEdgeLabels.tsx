// The Map's labels on the edges of the card that's hovered or selected, above every card
// (WorkingSetCanvas.tsx). The map moves its camera without rendering, so the labels are told their
// scale through `scaleRef` and place themselves again by it: a wheel tick renders these few and
// not the map, and the scale they're drawn at is always the one they were placed for.
import { useLayoutEffect, useMemo, useState, type RefObject } from 'react';
import type { NodeBox } from '../canvas/workingSet';
import { edgeLabelPos } from '../canvas/workingSetLayout';
import type { Curve } from '../lineage';

export type LabelledEdge = { id: string; text: string; curve: Curve };

export function WorkingSetEdgeLabels({ edges, boxes, scaleRef }: { edges: LabelledEdge[]; boxes: NodeBox[]; scaleRef: RefObject<((scale: number) => void) | null> }) {
  const [scale, setScale] = useState(1);
  useLayoutEffect(() => {
    scaleRef.current = setScale;
    return () => {
      scaleRef.current = null;
    };
  }, [scaleRef]);
  const labels = useMemo(() => {
    const placed: NodeBox[] = [];
    return edges.map((e) => {
      const pos = edgeLabelPos(e.curve, e.text, boxes, placed, scale);
      placed.push(pos.box);
      return { id: e.id, text: e.text, x: pos.x, y: pos.y };
    });
  }, [edges, boxes, scale]);
  if (labels.length === 0) return null;
  return (
    <div className="ca-ws-labels" aria-hidden="true">
      {labels.map((l) => (
        <div key={l.id} className="ca-ws-edge-label" style={{ transform: `translate(${l.x.toFixed(1)}px, ${l.y.toFixed(1)}px) translate(-50%, -50%) scale(${scale.toFixed(3)})` }}>
          {l.text}
        </div>
      ))}
    </div>
  );
}
