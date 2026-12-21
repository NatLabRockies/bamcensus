from __future__ import annotations

from collections.abc import Iterable
import os
from typing import TYPE_CHECKING, Any, Optional, Union

from . import _internal

if TYPE_CHECKING:
    import geopandas as gpd


def run_acs_tiger(
    year: int,
    *,
    geoids: Optional[Union[str, Iterable[str]]] = None,
    polygon: Optional[Any] = None,
    spatial_predicate: Optional[str] = None,
    min_overlap: Optional[float] = None,
    output_resolution: Optional[str] = None,
    acs_query: Optional[Union[str, Iterable[str]]] = None,
    acs_type: Optional[str] = None,
    acs_token: Optional[str] = None,
    base_url: Optional[str] = None,
    keep_tiger_fields: Optional[bool] = None,
    max_retries: Optional[int] = None,
    **kwds: Any,
) -> gpd.GeoDataFrame:
    """Query ACS data and join with TIGER/Line geometries for GEOIDs or a polygon.

    Args:
        year: ACS and TIGER/Line vintage year (e.g., ``2020``).
        geoids: Comma-separated GEOID string or iterable of GEOIDs (mutually exclusive with ``polygon``).
        polygon: Study area polygon as WKT/GeoJSON/file path, Shapely geometry, GeoDataFrame/GeoSeries, or GeoJSON mapping.
        spatial_predicate: Predicate for ``polygon`` queries: ``"intersects"`` (default), ``"centroid_within"``, ``"within"``, or ``"area_overlap:<fraction>"``.
        min_overlap: Overlap fraction in ``(0, 1]`` when ``spatial_predicate="area_overlap"``.
        output_resolution: Target ``GeoidType`` (``"state"``, ``"county"``, ``"county_subdivision"``, ``"place"``, ``"census_tract"``, ``"block_group"``). Required for ``polygon`` queries.
        acs_query: ACS variable names as a comma-separated string or iterable (defaults to ``"B01001_001E"``).
        acs_type: Survey type: ``"five_year"`` (default) or ``"one_year"``.
        acs_token: Census API token (defaults to the ``CENSUS_API_TOKEN`` environment variable).
        base_url: Optional custom ACS API base URL.
        keep_tiger_fields: Whether to retain all TIGER/Line DBF attributes on output rows.
        max_retries: Maximum retries for transient HTTP/streaming failures (defaults to ``3``).
        **kwds: Additional keyword aliases forwarded to the native layer (e.g., ``wildcard``, ``variables``, ``acs_api_token``).

    Returns:
        geopandas.GeoDataFrame: Joined rows in ``EPSG:4326`` with ``geoid``, ``name``, ``value``, and ``geometry`` columns.
    """
    all_kwds: dict[str, Any] = {
        "geoids": geoids,
        "polygon": polygon,
        "spatial_predicate": spatial_predicate,
        "min_overlap": min_overlap,
        "output_resolution": output_resolution,
        "acs_query": acs_query,
        "acs_type": acs_type,
        "acs_token": acs_token,
        "base_url": base_url,
        "keep_tiger_fields": keep_tiger_fields,
        "max_retries": max_retries,
        **kwds,
    }
    normalized = _internal._normalize_kwargs(all_kwds)
    data = _internal._require_api().run_acs_tiger_python(year, **normalized)
    return _internal._records_to_geodataframe(data)


def search_acs_variables(
    year: int,
    query: str = "",
    acs_type: str = "five_year",
    limit: int = 25,
    base_url: Optional[str] = None,
    cache_policy: Optional[str] = None,
    cache_dir: Optional[Union[str, os.PathLike]] = None,
    max_age_secs: Optional[int] = None,
    max_retries: Optional[int] = None,
) -> list[dict[str, Any]]:
    """Search cached or live Census ACS variables by name, label, or concept.

    Args:
        year: ACS vintage year.
        query: Case-insensitive substring matched against variable ``name``, ``label``, or ``concept``.
        acs_type: Survey type: ``"five_year"`` (default) or ``"one_year"``.
        limit: Maximum number of matching variables to return.
        base_url: Optional custom ACS API base URL.
        cache_policy: Local disk cache policy: ``"use"`` (default), ``"refresh"``, or ``"disabled"``.
        cache_dir: Optional override for the local cache directory.
        max_age_secs: Optional maximum cache age in seconds before refreshing.
        max_retries: Maximum retries for transient HTTP failures (defaults to ``3``).

    Returns:
        list[dict[str, Any]]: Matching variable metadata dicts with ``name``, ``label``, ``concept``, ``group``, and ``predicate_type``.
    """
    cache_dir_str = os.fspath(cache_dir) if cache_dir is not None else None
    return list(
        _internal._require_api().search_acs_variables_python(
            year,
            query,
            acs_type,
            limit,
            base_url,
            cache_policy,
            cache_dir_str,
            max_age_secs,
            max_retries,
        )
    )


def validate_acs_variables(
    year: int,
    variables: Union[str, Iterable[str]],
    acs_type: str = "five_year",
    base_url: Optional[str] = None,
    cache_policy: Optional[str] = None,
    cache_dir: Optional[Union[str, os.PathLike]] = None,
    max_age_secs: Optional[int] = None,
    max_retries: Optional[int] = None,
) -> None:
    """Validate ACS variable names against cached or live Census ``variables.json``.

    Args:
        year: ACS vintage year.
        variables: Variable names as a comma-separated string or iterable of strings.
        acs_type: Survey type: ``"five_year"`` (default) or ``"one_year"``.
        base_url: Optional custom ACS API base URL.
        cache_policy: Local disk cache policy: ``"use"`` (default), ``"refresh"``, or ``"disabled"``.
        cache_dir: Optional override for the local cache directory.
        max_age_secs: Optional maximum cache age in seconds before refreshing.
        max_retries: Maximum retries for transient HTTP failures (defaults to ``3``).

    Raises:
        ValueError: If any variable is unknown or predicate-only.
    """
    if isinstance(variables, str):
        var_list = [v.strip() for v in variables.split(",") if v.strip()]
    else:
        var_list = [str(v).strip() for v in variables if v is not None and str(v).strip()]
    cache_dir_str = os.fspath(cache_dir) if cache_dir is not None else None
    _internal._require_api().validate_acs_variables_python(
        year,
        var_list,
        acs_type,
        base_url,
        cache_policy,
        cache_dir_str,
        max_age_secs,
        max_retries,
    )
