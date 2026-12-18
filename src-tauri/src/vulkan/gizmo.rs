//! Математика экранного Transform Gizmo для нативного Vulkan viewport.

use cgmath::{InnerSpace, Matrix4, Point3, Vector3, Vector4};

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

    /// Преобразует ось в единичный мировой вектор cgmath.
    pub fn vector(self) -> Vector3<f32> {
        let direction = self.direction();
        Vector3::new(direction[0], direction[1], direction[2])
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

/// Вычисляет координату ближайшей точки на мировой оси относительно луча мыши.
///
/// Параметр измеряется в мировых единицах от pivot вдоль axis.
/// Возвращает None для почти параллельных луча и оси, некорректных данных
/// или пересечения за началом луча.
pub fn ray_axis_parameter(
    ray_origin: Point3<f32>,
    ray_direction: Vector3<f32>,
    pivot: Point3<f32>,
    axis: Vector3<f32>,
) -> Option<f32> {
    let ray_length_squared = ray_direction.magnitude2();
    let axis_length_squared = axis.magnitude2();
    if !ray_length_squared.is_finite()
        || !axis_length_squared.is_finite()
        || ray_length_squared <= 1.0e-12
        || axis_length_squared <= 1.0e-12
    {
        return None;
    }

    let direction = ray_direction / ray_length_squared.sqrt();
    let axis = axis / axis_length_squared.sqrt();
    let offset = ray_origin - pivot;

    // Решаем задачу ближайших точек для луча и бесконечной мировой оси.
    let a = direction.dot(direction);
    let b = direction.dot(axis);
    let c = axis.dot(axis);
    let d = direction.dot(offset);
    let e = axis.dot(offset);
    let denominator = a * c - b * b;

    if !denominator.is_finite() || denominator.abs() <= 1.0e-6 {
        return None;
    }

    let ray_parameter = (b * e - c * d) / denominator;
    let axis_parameter = (a * e - b * d) / denominator;
    if ray_parameter < 0.0 || !axis_parameter.is_finite() {
        return None;
    }

    Some(axis_parameter)
}

/// Возвращает мировое смещение вдоль оси между двумя положениями курсора.
pub fn axis_drag_delta(
    start_ray: (Point3<f32>, Vector3<f32>),
    current_ray: (Point3<f32>, Vector3<f32>),
    pivot: Point3<f32>,
    axis: Vector3<f32>,
) -> Option<f32> {
    let start = ray_axis_parameter(start_ray.0, start_ray.1, pivot, axis)?;
    let current = ray_axis_parameter(current_ray.0, current_ray.1, pivot, axis)?;
    let delta = current - start;
    delta.is_finite().then_some(delta)
}

/// Пересекает луч курсора с плоскостью вращения вокруг pivot. 
///
/// Возвращает мировую точку только для пересечения перед началом луча.
/// Параллельные лучи и нечисловые результаты безопасно отклоняются.
pub fn ray_plane_intersection(
    ray_origin: Point3<f32>,
    ray_direction: Vector3<f32>,
    plane_point: Point3<f32>,
    plane_normal: Vector3<f32>,
) -> Option<Point3<f32>> {
    let direction_length_squared = ray_direction.magnitude2();
    let normal_length_squared = plane_normal.magnitude2();

    if !direction_length_squared.is_finite()
        || !normal_length_squared.is_finite()
        || direction_length_squared <= 1.0e-12
        || normal_length_squared <= 1.0e-12
    {
        return None;
    }

    let direction = ray_direction / direction_length_squared.sqrt();
    let normal = plane_normal / normal_length_squared.sqrt();
    let denominator = direction.dot(normal);

    if !denominator.is_finite() || denominator.abs() <= 1.0e-6 {
        return None;
    }

    let distance = (plane_point - ray_origin).dot(normal) / denominator;
    if !distance.is_finite() || distance < 0.0 {
        return None;
    }

    let point = ray_origin + direction * distance;
    (point.x.is_finite() && point.y.is_finite() && point.z.is_finite())
        .then_some(point)
}

/// Вычисляет подписанный угол вращения между двумя точками в плоскости оси.
///
/// Результат находится в диапазоне [-PI, PI] и измеряется в радианах.
pub fn signed_rotation_angle(
    start: Vector3<f32>,
    current: Vector3<f32>,
    axis: Vector3<f32>,
) -> Option<f32> {
    let start_length_squared = start.magnitude2();
    let current_length_squared = current.magnitude2();
    let axis_length_squared = axis.magnitude2();

    if !start_length_squared.is_finite()
        || !current_length_squared.is_finite()
        || !axis_length_squared.is_finite()
        || start_length_squared <= 1.0e-12
        || current_length_squared <= 1.0e-12
        || axis_length_squared <= 1.0e-12
    {
        return None;
    }

    let start = start / start_length_squared.sqrt();
    let current = current / current_length_squared.sqrt();
    let axis = axis / axis_length_squared.sqrt();

    // atan2 сохраняет направление вращения и корректно обрабатывает переход через PI.
    let sine = axis.dot(start.cross(current));
    let cosine = start.dot(current);
    let angle = sine.atan2(cosine);

    angle.is_finite().then_some(angle)
}

/// Вычисляет угол drag по двум лучам мыши вокруг мировой оси.
pub fn rotation_drag_angle(
    start_ray: (Point3<f32>, Vector3<f32>),
    current_ray: (Point3<f32>, Vector3<f32>),
    pivot: Point3<f32>,
    axis: Vector3<f32>,
) -> Option<f32> {
    let start_hit = ray_plane_intersection(start_ray.0, start_ray.1, pivot, axis)?;
    let current_hit = ray_plane_intersection(current_ray.0, current_ray.1, pivot, axis)?;

    signed_rotation_angle(start_hit - pivot, current_hit - pivot, axis)
}

/// Выбирает кольцо Rotate Gizmo по расстоянию курсора до экранных сегментов.
///
/// Каждое кольцо строится в мировой плоскости, перпендикулярной своей оси.
/// Проекция выполняется тем же view-projection, что используется для viewport.
pub fn pick_rotation_axis(
    cursor: ScreenPoint,
    view_projection: Matrix4<f32>,
    pivot: [f32; 3],
    radius: f32,
    width: u32,
    height: u32,
    hit_radius: f32,
    segments: usize,
) -> Option<(GizmoAxis, f32)> {
    if !radius.is_finite()
        || radius <= 1.0e-6
        || !hit_radius.is_finite()
        || hit_radius <= 0.0
        || segments < 8
    {
        return None;
    }

    let center = Point3::new(pivot[0], pivot[1], pivot[2]);
    let ring_specs = [
        (GizmoAxis::X, Vector3::new(0.0, 1.0, 0.0), Vector3::new(0.0, 0.0, 1.0)),
        (GizmoAxis::Y, Vector3::new(1.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0)),
        (GizmoAxis::Z, Vector3::new(1.0, 0.0, 0.0), Vector3::new(0.0, 1.0, 0.0)),
    ];
    let mut nearest: Option<(GizmoAxis, f32)> = None;

    for (axis, basis_u, basis_v) in ring_specs {
        let mut previous = None;
        let mut first = None;

        for segment in 0..=segments {
            let angle = std::f32::consts::TAU * segment as f32 / segments as f32;
            let world_point = center
                + (basis_u * angle.cos() + basis_v * angle.sin()) * radius;
            let Some(screen_point) = project_point(
                view_projection,
                [world_point.x, world_point.y, world_point.z],
                width,
                height,
            ) else {
                previous = None;
                continue;
            };

            if first.is_none() {
                first = Some(screen_point);
            }
            if let Some(start) = previous {
                if let Some((distance, _)) = distance_to_segment(cursor, start, screen_point) {
                    if distance <= hit_radius
                        && nearest.map_or(true, |(_, best_distance)| distance < best_distance)
                    {
                        nearest = Some((axis, distance));
                    }
                }
            }
            previous = Some(screen_point);
        }

        // Замыкаем кольцо, если последняя точка была видна после проекции.
        if let (Some(start), Some(end)) = (first, previous) {
            if let Some((distance, _)) = distance_to_segment(cursor, end, start) {
                if distance <= hit_radius
                    && nearest.map_or(true, |(_, best_distance)| distance < best_distance)
                {
                    nearest = Some((axis, distance));
                }
            }
        }
    }

    nearest
}

#[cfg(test)]
mod tests {
    use super::{
        axis_drag_delta, distance_to_segment, pick_axis, pick_rotation_axis, project_point, ray_axis_parameter,
        ray_plane_intersection, rotation_drag_angle, signed_rotation_angle, GizmoAxis,
        ScreenPoint,
    };
    use cgmath::{Matrix4, Point3, SquareMatrix, Vector3};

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
        assert_eq!(pick_axis(center, center, endpoints, 8.0), None);
    }

    #[test]
    fn rotation_picker_hits_a_projected_ring() {
        let hit = pick_rotation_axis(
            ScreenPoint { x: 600.0, y: 300.0 },
            Matrix4::identity(),
            [0.0, 0.0, 0.0],
            0.5,
            800,
            600,
            3.0,
            64,
        );

        assert!(hit.is_some(), "курсор на кольце должен выбрать ось вращения");
        assert!(hit.is_some_and(|(_, distance)| distance <= 3.0));
    }

    #[test]
    fn rotation_picker_rejects_cursor_outside_all_rings() {
        assert!(pick_rotation_axis(
            ScreenPoint { x: 10.0, y: 10.0 },
            Matrix4::identity(),
            [0.0, 0.0, 0.0],
            0.5,
            800,
            600,
            5.0,
            64,
        )
        .is_none());
    }

    #[test]
    fn rotation_picker_rejects_invalid_ring_parameters() {
        assert!(pick_rotation_axis(
            ScreenPoint { x: 400.0, y: 300.0 },
            Matrix4::identity(),
            [0.0, 0.0, 0.0],
            0.0,
            800,
            600,
            5.0,
            64,
        )
        .is_none());
    }

    #[test]
    fn ray_axis_parameter_projects_cursor_ray_onto_world_axis() {
        let parameter = ray_axis_parameter(
            Point3::new(2.0, 0.0, 10.0),
            Vector3::new(0.0, 0.0, -1.0),
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
        )
        .expect("perpendicular ray and axis have a stable closest point");

        assert!((parameter - 2.0).abs() < 1.0e-5);
    }

    #[test]
    fn ray_axis_parameter_rejects_parallel_ray() {
        let parameter = ray_axis_parameter(
            Point3::new(0.0, 0.0, 2.0),
            Vector3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
        );

        assert!(parameter.is_none());
    }

    #[test]
    fn ray_plane_intersection_finds_forward_hit() {
        let hit = ray_plane_intersection(
            Point3::new(1.0, 2.0, 5.0),
            Vector3::new(0.0, 0.0, -1.0),
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
        )
        .expect("ray should hit the rotation plane");

        assert!((hit.x - 1.0).abs() < 1.0e-5);
        assert!((hit.y - 2.0).abs() < 1.0e-5);
        assert!(hit.z.abs() < 1.0e-5);
    }

    #[test]
    fn ray_plane_intersection_rejects_parallel_and_behind_rays() {
        assert!(ray_plane_intersection(
            Point3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
        )
        .is_none());

        assert!(ray_plane_intersection(
            Point3::new(0.0, 0.0, 1.0),
            Vector3::new(0.0, 0.0, 1.0),
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
        )
        .is_none());
    }

    #[test]
    fn signed_rotation_angle_preserves_rotation_direction() {
        let angle = signed_rotation_angle(
            Vector3::new(1.0, 0.0, 0.0),
            Vector3::new(0.0, 1.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
        )
        .expect("valid vectors should produce an angle");

        assert!((angle - std::f32::consts::FRAC_PI_2).abs() < 1.0e-5);
    }

    #[test]
    fn rotation_drag_angle_uses_cursor_ray_intersections() {
        let start = (
            Point3::new(1.0, 0.0, 10.0),
            Vector3::new(0.0, 0.0, -1.0),
        );
        let current = (
            Point3::new(0.0, 1.0, 10.0),
            Vector3::new(0.0, 0.0, -1.0),
        );
        let angle = rotation_drag_angle(
            start,
            current,
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
        )
        .expect("cursor rays should intersect the rotation plane");

        assert!((angle - std::f32::consts::FRAC_PI_2).abs() < 1.0e-5);
    }

    #[test]
    fn rotation_drag_angle_rejects_cursor_at_pivot() {
        let ray = (
            Point3::new(0.0, 0.0, 10.0),
            Vector3::new(0.0, 0.0, -1.0),
        );
        assert!(rotation_drag_angle(
            ray,
            ray,
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
        )
        .is_none());
    }

    #[test]
    fn axis_drag_delta_returns_world_distance_along_axis() {
        let start = (
            Point3::new(0.0, 0.0, 10.0),
            Vector3::new(0.0, 0.0, -1.0),
        );
        let current = (
            Point3::new(3.5, 0.0, 10.0),
            Vector3::new(0.0, 0.0, -1.0),
        );
        let delta = axis_drag_delta(
            start,
            current,
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
        )
        .expect("both cursor rays should intersect the axis");

        assert!((delta - 3.5).abs() < 1.0e-5);
    }
}
