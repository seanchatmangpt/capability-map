
import os
import json

def get_language(files):
    if 'Cargo.toml' in files: return 'rust'
    if 'package.json' in files: return 'node'
    if 'go.mod' in files: return 'go'
    if 'requirements.txt' in files: return 'python'
    if 'pom.xml' in files: return 'java'
    return 'unknown'

def find_projects(start_dir):
    projects = []
    marker_files = {'Cargo.toml', 'package.json', 'go.mod', 'requirements.txt', 'pom.xml'}
    exclude_dirs = {'.git', 'node_modules', 'target', 'venv', 'build', 'dist', '.cache', '.claude', '.cpmp', 'Library', 'Applications', '.asdf', '.ansible', '.npm', '.cargo', '.vscode', '.gradle'}
    
    for root, dirs, files in os.walk(start_dir):
        # Print for debugging
        if '/kgn/' in root:
            print(f"Checking {root}...")
            
        # Modify dirs in-place to exclude
        dirs[:] = [d for d in dirs if d not in exclude_dirs]
        
        # Check if current directory has a marker file
        found_markers = [f for f in files if f in marker_files]
        if found_markers:
            # We found a project root.
            # Avoid adding the root itself if it's just the start_dir
            if root != start_dir:
                projects.append({
                    "path": root,
                    "language": get_language(files),
                    "root": root
                })
            # Once we find a marker, we can stop searching this directory's children
            dirs[:] = []
            
    return projects

projects = find_projects('/Users/sac/')
# Sort by path
projects.sort(key=lambda x: x['path'])
with open('/Users/sac/capability-map/.cpmp/portfolio-manifest.json', 'w') as f:
    json.dump({"projects": projects}, f, indent=2)
print(f"Found {len(projects)} projects.")
