use crate::{EdgeSegment, Phase, PortalPoint, TeleportFx};

pub(crate) struct NoopFx;

impl TeleportFx for NoopFx {
    fn play(&self, _phase: Phase, _segment: EdgeSegment, _portal: PortalPoint) {}
}
