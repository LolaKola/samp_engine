//! Математика экранного Transform Gizmo для нативного Vulkan viewport.

use cgmath::{Matrix4, Vector4};

/// Ось мирового перемещения.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GizmoAxis {
    X,
    Y,
    Z,
}

impl GizmoAxis {
    /// Возвращает единичный вектор мировой оси.
    pub fn direction(self) -> [f32; 3] {
        match self {
            Self::X => [1.0, 0.0, 0.0],
            Self::Y => [0.0, 1.0, 0.0],
            Self::Z => [0.0, 0.0, 1.0],
        }
    }

    /// Возвращает цвет оси в формате RGBA.
    pub fn color(self) -> [f32; 4] {
        match self {
            Self::X => [1.0, 0.18, 0.16, 1.0],
            Self::Y => [0.25, 0.92, 0.35, 1.0],
            Self::Z => [0.2, 0.52, 1.0, 1.0],
        }
    }
}

/// Координаты точки на экране.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenPoint {
    pub x: f32,
    pub y: f32,
}

/// Проекция мировой точки в клиентские координаты viewport.
pub fn project_point(
    view_projection: Matrix4<f32>,
    point: [f32; 3],
    width: u32,
    height: u32,
) -> Option<ScreenPoint> {
    if width == 0 || height == 0 {
        return None;
    }

    let clip = view_projection * Vector4::new(point[0], point[1], point[2], 1.0);
    if !clip.w.is_finite() || clip.w <= 1.0e-5 {
        return None;
    }

    let ndc_x = clip.x / clip.w;
    let ndc_y = clip.y / clip.w;
    if !ndc_x.is_finite() || !ndc_y.is_finite() {
        return None;
    }

    Some(ScreenPoint {
        x: (ndc_x + 1.0) * 0.5 * width as f32,
        y: (ndc_y + 1.0) * 0.5 * height as f32,
    })
}

/// Находит расстояние от точки до конечного экранного отрезка и параметр вдоль него.
pub fn distance_to_segment(
    point: ScreenPoint,
    start: ScreenPoint,
    end: ScreenPoint,
) -> Option<(f32, f32)> {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let length_squared = dx * dx + dy * dy;
    if !length_squared.is_finite() || length_squared <= 1.0e-6 {
        return None;
    }

    let t = (((point.x - start.x) * dx + (point.y - start.y) * dy) / length_squared)
        .clamp(0.0, 1.0);
    let closest_x = start.x + dx * t;
    let closest_y = start.y + dy * t;
    let distance = ((point.x - closest_x).powi(2) + (point.y - closest_y).powi(2)).sqrt();
    Some((distance, t))
}

/// Выбирает ближайшую ось в пределах hit radius; начало оси не перехватывает центр объекта.
pub fn pick_axis(
    cursor: ScreenPoint,
    center: ScreenPoint,
    endpoints: [(GizmoAxis, ScreenPoint); 3],
    hit_radius: f32,
) -> Option<(GizmoAxis, f32)> {
    let mut nearest: Option<(GizmoAxis, f32, f32)> = None;

    for (axis, endpoint) in endpoints {
        let Some((distance, t)) = distance_to_segment(cursor, center, endpoint) else {
            continue;
        };
        if !(0.12..=1.0).contains(&t) || distance > hit_radius {
            continue;
        }

        if nearest.as_ref().map_or(true, |(_, best_distance, _)| distance < *best_distance) {
            nearest = Some((axis, distance, t));
        }
    }

    nearest.map(|(axis, _, t)| (axis, t))
}

#[cfg(test)]
mod tests {
    use super::{distance_to_segment, pick_axis, project_point, GizmoAxis, ScreenPoint};
    use cgmath::{Matrix4, SquareMatrix};

    #[test]
    fn projection_maps_identity_center_to_viewport_center() {
        let point = project_point(Matrix4::identity(), [0.0, 0.0, 0.0], 800, 600)
            .expect("center point must be projectable");
        assert!((point.x - 400.0).abs() < 1.0e-5);
        assert!((point.y - 300.0).abs() < 1.0e-5);
    }

    #[test]
    fn segment_distance_returns_nearest_point_and_parameter() {
        let result = distance_to_segment(
            ScreenPoint { x: 5.0, y: 3.0 },
            ScreenPoint { x: 0.0, y: 0.0 },
            ScreenPoint { x: 10.0, y: 0.0 },
        )
        .expect("non-degenerate segment");
        assert!((result.0 - 3.0).abs() < 1.0e-5);
        assert!((result.1 - 0.5).abs() < 1.0e-5);
    }

    #[test]
    fn axis_picker_ignores_center_and_selects_nearest_axis() {
        let center = ScreenPoint { x: 100.0, y: 100.0 };
        let endpoints = [
            (GizmoAxis::X, ScreenPoint { x: 190.0, y: 100.0 }),
            (GizmoAxis::Y, ScreenPoint { x: 100.0, y: 10.0 }),
            (GizmoAxis::Z, ScreenPoint { x: 145.0, y: 145.0 }),
        ];
        assert_eq!(
            pick_axis(ScreenPoint { x: 160.0, y: 102.0 }, center, endpoints, 8.0),
            Some((GizmoAxis::X, 2.0 / 3.0))
        );
        assert_eq!(
            pick_axis(center, center, endpoints, 8.0),
            None
        );
    }
}
